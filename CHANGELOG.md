# Changelog

## 1.12.0 — 2027-01-01
**Added**
- “Allow running commands on servers” (Settings → Security, on by default; each server: as in the general settings,
  allow, forbid). Off: no command is run on the server, what was running is ended, processes, disks and the graphs are
  read over SFTP, and the pages and buttons that need a command say so, with the way to the setting. The terminal you
  open yourself is not affected. The list of commands is in `docs/COMMANDS.md`.
- Android app (Android 7+, arm64 and x86_64), the same core and interface in a touch arrangement: servers and folders,
  terminal with a row of extra keys, files, editor, task manager of a server, notes, settings in the 8 languages; phone
  and tablet layouts; "Back"; sessions kept through rotation and in the background (a notification shows them).
- Android: files through the system chooser and "Share", fingerprint unlock (off by default), no screenshots on screens
  with passwords, no backup of the app's data.
- Android: "This phone" — memory, storage, battery, network, core frequencies, uptime; with "Usage access" turned on,
  the apps with their usage time, size and traffic.
- Export and import of servers in one encrypted file (`.d256x`), on the computer and on the phone: choice of servers,
  duplicates resolved one by one or all at once, private keys only when ticked.
- Windows task manager: a process is found by its window (hold the button and drag it onto the window).
- Startup: the publisher of a program and the startup tasks of Microsoft Store apps (Windows); the autostart entries of
  the desktop (this computer under Linux).
- Users: "Disconnect session" with a confirmation (Windows); another person's session needs administrator rights,
  asked for that one action.

**Fixed**
- Android: the export of the settings is saved to the chosen folder (it was written to a temporary copy and lost);
  the copy of a key file made for "Load into the vault" is removed right after reading.
- Deleting a folder that holds a name that is not UTF-8 says why it cannot, instead of "No such file".
- Import of servers: a wrong password or a broken file is told in words about the file.
- Changing the language with sessions open no longer leaves their shells running on the servers: the computer asks
  whether to close them now or to change the language when they are closed; Android changes it when they are closed.
- After a lost connection the questions no longer lie on each other: one at a time, with the name of the server; a
  password or passphrase typed once serves every session of that server in that reconnection (kept in memory, not
  saved); the sessions not answered for yet wait.
- Android: when the render process of the WebView dies, the app stays: the screen is made again and takes over the
  sessions, their terminals (the last 256 KB of output) and unsaved files of the editor.
- Android, on-screen keyboard in the terminal: a word typed before is no longer sent a second time into a later
  command, and a letter is no longer lost now and then. The keyboard is asked for no suggestions, no correction, no
  capitals, and not to learn what is typed there.
- Android: the fields (address, user, path, search and the others) are no longer capitalized or corrected by the
  keyboard.
- Monitor column: two indicators ticked one after the other no longer lose the first tick while it is being saved.

**Changed**
- CI also builds a test APK for Android (artifact `d256Shell-android`: “d256 Shell Test”, package
  `com.dest1256.d256shell.test`, signed with the public test key of the repository).

## 1.11.2 — 2027-01-01
Development only: the program is that of 1.11.1.

**Fixed**
- The Windows lint works in a clean clone: `ui/dist` is built first when it is not there.
- Tests read the command line of `ssh` only when the process has become `ssh` (`/proc/<pid>/cmdline` was sometimes still empty).
- Tests of a host that does not answer use a silent server of the test network (`sshd-silent`) and no longer depend on how the network treats `10.255.255.1`.

**Changed**
- `check-fast.sh` and `check-all.sh` start from a clean clone on the host (`scripts/dev.sh` makes the containers) and fail if they change a file that git sees. Processors, memory and parallel jobs can be limited (`D256_CPUS`, `D256_MEMORY`, `D256_JOBS`, `E2E_WORKERS`); the dev image is built again only for a new Dockerfile.
- CI: `build` and `arm64` run on every push to a version branch, and their jobs have different names; the branch offers `d256Shell.zip` for Windows x64.
- Releases: `scripts/release.sh X.Y.Z [--dry-run]`. `release.yml` builds nothing for a tag whose commit is not in `main` or has no green CI.

## 1.11.1 — 2027-01-01
**Added**
- The page of one disk has a table “Read and written”: this session, since the computer or server started, and **over the life of the disk** (SMART, only read) with the hours it was powered on. On Linux and on a server it asks `smartctl`, then `nvme`, then `udisks2`, whatever is installed; without `sudo`, without waking a sleeping disk. Windows needs no administrator: NVMe disks and SATA disks with Device Statistics answer. A missing figure is “—” with the reason, and with the command that installs smartmontools.
- “Space” on that page says how full the disk is as a whole, above the bar.

**Changed**
- The colour of how full a disk is changes smoothly: green up to half, yellow at 75 %, orange at 90 %, red at 100 % — on every bar of disk space.
- On the page of one disk the partitions have a bar and “used of total”, without a percentage.

## 1.11.0 — 2026-12-30
**Added**
- **Task manager:** the “Monitor” tab of a session is now “Task Manager”, with a switch “Simple | Advanced”. A local session shows this computer, an SSH session its server. It has a **simple** view (Performance, Processes with the groups Applications, Background and System, and Details) and an **advanced** one (Ctrl+E: tree or table, column sets, small graphs), search, colours by load and a menu on a process.
- **Actions on processes:** end, end with all it has started, suspend and resume, priority and processor cores; on Linux also a signal and `nice`. Each is confirmed, and the process number is checked against its start time, so a reused number is not touched. A system process, or the `sshd` of the session itself, asks for a tick.
- On Windows, what the program may not do is asked through the Windows permission prompt, for that one action.

- **Who uses it:** in the menu of a file or folder (the file panel of a session and both panes of the SFTP manager), as a button on the message when a delete, rename or overwrite did not work, and on a failed transfer (upload or download). It shows the processes, their users, what they hold and how (open, working folder, running from there, loaded), for a folder with everything inside. From there: show in the task manager, close the program, end it by force, try again. What d256 Shell itself holds is named with its tab. On a Linux server it also says why a removal is refused: rights, `chattr +i`, a mount point, a read-only file system.
- The task manager shows when a process was started on Linux too.
- The columns of its tables can be made wider or narrower by dragging the edge of a heading (double click: as before); a text that does not fit is shown whole on hover. On Windows the accounts of this computer are shown without its name (the full one is in the tip).
- **Properties of a process** and a **panel under the list** (advanced view; a double click opens a window of its own, several may be open): general facts with the working folder and the service, graphs, threads, modules, open files, network connections, memory, environment variables (what looks like a secret is hidden until you ask) and permissions.
- **Network** and **Disk** (“I/O” on Windows) tabs: who listens and who is connected, who reads and writes now (on Linux, with the file).
- **Who uses a port** and **Who holds a file**: buttons of the advanced view.
- **Services** (Windows, systemd, `/etc/init.d` with procd on OpenWrt): start, stop, restart; on Windows also the startup type. Each is confirmed; the login, the network and the firewall ask for a tick as well. On Linux this needs root: no `sudo`.
- **Startup:** what starts with the system is switched off and on again, never removed. On Windows the same way Task Manager does it, so both show the same. Lines of `crontab` are only shown.
- **Users:** processor, memory and processes of each. **Fewer details:** only the applications (on a server, your processes).

**Changed**
- The command the task manager runs on a server says in `ps` that it belongs to d256 Shell.
- **The monitor is the “Performance” tab of the task manager**, in both views, with everything it had: graphs, disks, networks, video cards, order of blocks, hiding, names, settings. The graphs under the terminal open it. It is the default; the view and the tab are remembered for each server. While it is looked at, the list of processes is not read. The item “Processes” of its list (Windows) goes to the processes.
- Names that said “monitor” now say “Task Manager” (the engine and the settings section) or “graph column” (the column beside the terminal).
- Services show “Running” in words of their own (in Russian they said “Активных”); the tab “Details” and the button “Send” of a signal are translated apart from other words.
- On “Processes” the free width goes to the name; the status column is narrow.
- The reading command of the task manager and what it runs are no longer marked as new or ended in the list.
- On a server the task manager reads the processes with one command that lives only while the manager is on screen. Where no commands can be run, it reads `/proc` over SFTP every 5 seconds and only shows.
- On Linux with the system OpenSSH, that command goes over the shared connection of the session; no new login is made.
- On the CPU page of this computer on Windows, the number of threads is shown, and rows without data are hidden.

**Security**
- Linux: `zbus` 5.19.2 and `zvariant` 5.15.2 (RUSTSEC-2026-0740, RUSTSEC-2026-0741: a local program could cut d256 Shell off from D-Bus or make it use up memory). The exception for RUSTSEC-2026-0724 is no longer needed and is removed.

## 1.10.7 — 2026-12-29
**Added**
- **Read from and written to the disks since the connection** (servers and this computer). A block “This session” on the “Disk space” page and on the page of a disk: data read and written, over what time, the average speed, and below it the totals since the computer started. Every disk card has a line “↓ … ↑ … this session”. The bar under the terminal has a new item, off by default.
- Counting starts with the connection, not with opening the monitor; for this computer with the start of the program. A broken connection and reconnecting do not reset it, a restart of the server does; “Reset to zero” starts anew; nothing is kept after the tab is closed.
- The totals are those of the physical disks: partitions, LVM, RAID, dm-crypt and ZFS volumes on them are not counted a second time. A disk plugged in during the session counts from then on; a pulled one keeps its last value and is marked. Without counters the program says “No data”, not 0.

**Changed**
- On the page of a disk, the figure of the “Space” block that says how fast the disk fills up is called “Fill rate” in all languages (in Russian it read as a consumption “this session”).

## 1.10.6 — 2026-12-29
**Fixed**
- **The graphs of the bar under the terminal stopped moving** after the tab had been open for a while: they held the whole history (up to 23 minutes at 2 seconds) in a few dozen pixels, and drew it as a dense, regular pattern. They show the last minute now, like the monitor column and the “Monitor” tab.
- **The monitor stopped for good after one reading that the server did not answer** (sleep of the computer, a bad network), and the last figures stayed on screen as if they were current. It keeps asking now.
- **Figures that are not current are not shown as current:** after a missed reading the last figures and graphs wait, dimmed. When nothing comes for 10 seconds (or three intervals, whichever is longer) the bar says why instead of the figures, and the column and the “Monitor” tab say it above their graphs; a broken connection is told at once.
- **After a lost connection**, pressing Enter in the terminal brings the monitor back together with the terminal.
- **A server with one processor:** the CPU graph of the “Monitor” tab was empty.

## 1.10.5 — 2026-12-28
**Added**
- **Tabs can be moved.** Drag a tab along the strip, or up and down in the list on the left: it follows the pointer and the others make room. A tab that is not in front stays so. Home is always first. At the edge of a full strip it scrolls by itself (faster nearer the edge), and the wheel works. Esc or leaving the window puts the tab back.
- **Ctrl+Shift+PageUp / PageDown** move the active tab; the menu of a tab has “Move left” and “Move right” (in the list on the left “Move up” and “Move down”). Shift+PageUp / PageDown scroll the terminal as before.
- Ctrl+Tab and “Close tabs to the right” follow the new order, and it is remembered with the tabs (when Settings restore the tabs at start).

**Changed**
- **Ctrl+Shift+PageUp / PageDown no longer scroll the terminal:** they move the active tab. Scroll the terminal by a page with **Shift+PageUp / PageDown**.

**Fixed**
- **Windows, jump hosts:** `ssh.exe -W` (the process OpenSSH starts for the jump host) could be left running after the connection was closed, for example when the host behind the jump host stopped answering. Every `ssh` of the program now ends together with everything it started, also when the program itself crashes or is ended from the Task Manager.

**Known issues**
- **Windows:** a terminal through the system OpenSSH (`ssh.exe`) occasionally hangs, mostly through a jump host, rarely without one. The cause is not found. Close the tab and open it again, or use the built-in client.

## 1.10.4 — 2026-12-27
**Added**
- **The order of the indicators is yours.** Drag the cards of the monitor column by their titles and the rows of the “Indicators on the monitor” window, or use Alt+↑ / Alt+↓. With Shift a whole video card or all disks move; the headers in the window move all video cards or all disks. The list on the left of the “Monitor” tab is arranged the same way (Shift moves all disks, networks or video cards; “Default order” brings its order back). The order is kept after a restart, separately for this computer and for every server; a new device goes to the end of its group, an unplugged one keeps its place. “Default set” resets both the choice and the order.
- **The order of the networks is yours.** On the page “Networks” drag a network within its group, and the groups among themselves (the standard ones too), or use Alt+↑ / Alt+↓. “Sorting” offers “My order”, “By name”, “By speed” and “By traffic”; dragging a network switches to “My order”. A sort by figures is made again at most every 5 seconds and never under the mouse. The page and the list on the left share one order; hidden networks keep their place; a new one goes to the end of its group; veth networks have no place of their own (end of their group, by name). “Reset order” leaves names, groups and hidden networks. The order is kept for every server and for this computer.
- **ARM64 builds:** Windows (`d256Shell-arm64.zip`) and Linux (`.deb`, `.tar.gz`, `PKGBUILD-aarch64`), built and tested on ARM64 machines. The update check offers the file of the system and processor you run.

**Changed**
- The default order of the monitor column is that of 1.10.0 again: processor, memory, video cards (then the processor temperature), disk space and disks, network, processes. What you had ticked stays ticked. The list of the “Monitor” tab keeps its order.
- **Windows, a terminal through a jump host:** where the additional arguments of the server hold nothing but the jump host (`-J`) and the global ones are empty, “Automatic” opens it with the built-in client, which the files and the monitor use there already: one login instead of two (the reason is in the tooltip of the tab badge). With port forwarding or any other argument it stays the System OpenSSH, as before. Where the System OpenSSH shows no output and asks nothing for 20 seconds, the window says so.
- **The built-in terminal chosen by you** says once that port forwarding from the additional arguments does not work with it.
- Where a computer does not tell the frequency or the name of its processor, nothing is shown in their place (no dash).

**Fixed**
- **Dragging on Windows** in the settings of the bottom bar and between network groups did nothing: the window does not pass the browser’s own drag while files can be dropped into it.
- **Windows with OpenSSH older than 8.4:** the saved password was not filled in: the terminal’s own answer about the cursor position, which Windows asks for at the start, was taken for typing by the user.
- **Windows, a program folder with Cyrillic or other letters outside ASCII** on a drive without short (8.3) names: `ssh.exe` could not start the helper that gives it the saved password (“CreateProcessW failed error:2”), with and without a jump host. This was so in earlier versions too.
- **ARM Linux** (Raspberry Pi, OpenWrt, Ampere and others): the frequency of the processor is read from `cpufreq`, its name is told from the codes of the cores (with every kind of core and the number of them) and the board from the device tree, for servers and for this computer.

**Known issues**
- **Windows, jump hosts:** the OpenSSH of Windows (`ssh.exe`) occasionally hangs through a jump host: both logins are accepted and then nothing appears. “Automatic” does not use it there (see “Changed”). Otherwise close the tab and open it again.

## 1.10.3 — 2026-12-23
**Changed**
- **The license is now GPL-3.0-only** (it was MIT), with additional terms under section 7 (see `NOTICE`): keep the attribution of the original author, mark modified versions as changed; the name and the icon of d256 Shell are not licensed. Versions up to and including 1.10.2 remain available under the MIT License (`LICENSES/MIT-old.txt`). The program itself works as before.
- “About” shows the license, that there is no warranty, a link to the source code and the license text.
- Every build carries `LICENSE`, `NOTICE` and `THIRD-PARTY.txt` (the licenses of the libraries in it).

## 1.10.2 — 2026-12-23
**Added**
- **The page “Networks” of the monitor**, in the list right after the disks: the totals (receive, send, active, all) and every network of the device, hidden ones too, one per row with a switch, the type, state, link speed, IP address, receive and send, a small chart and the total transferred; a click opens the page of the adapter. Grouping by type (Physical, Bridges, Docker, Virtual, VPN), into groups of your own (create, rename, delete, drag networks between them) or none. The right button on an adapter: Hide or Show, Rename (the real name stays in the tooltip), To group. By default the list on the left leaves out virtual and Docker networks and adapters without a cable, told by `/sys/class/net` and by Windows, not by the name alone; your choice comes first, and “Hidden: N” leads to the page. The names, groups and switches are kept for every server and for this computer, “Reset” forgets them, and 1.10.1 started on the same data keeps them.
- **Video cards of a server** in the monitor, the column and the bar (in the bar they are off until ticked, and `nvidia-smi` runs only while a card is on screen). NVIDIA: load, video memory, temperature, power, clock, fan and processes, through one `nvidia-smi` per connection that ends when the card is no longer on screen, the tab is closed or the connection drops; one that stops answering does not stop the monitor. AMD and Intel: only what `/sys` gives, without commands. Where commands cannot be run the card says “No data” and suggests the built-in monitor engine; no new login is made and no question is asked. A server without a video card has no item; several cards are listed each under its name.

**Changed**
- **Properties of a folder** (on a server and on this computer, in the session explorer and in the SFTP manager) count its size by themselves, as Space does: the window opens at once and the figure grows. It is shown with the exact number of bytes, says what was counted (“Space used on disk” or “Sum of file sizes”), “at least” where a part could not be read, and the number of files and folders inside where the folder was walked (`du` does not tell it). Closing the window gives the count up and ends `du` on the server; a size counted before is shown at once, with “Recalculate”; the finished size stands in the list too. Several selected files and folders have common properties.
- **The total network speed** no longer counts the same traffic twice: it is the adapter with the default route (their sum if there are several), and without a route the physical adapters that are not in a bridge. The tooltip says what was counted.

**Fixed**
- **Scrolling in the monitor** no longer jumps back to the top when the figures are updated.

## 1.10.1 — 2026-12-23
**Added**
- **Disk space in the monitor.** A “Disk space” page under “Memory”: a card for every disk with its mount points, used of total, free, percent, a bar that changes colour at 80% and at 95% and, after a few minutes of watching, how fast it fills up; the page of a disk has a “Space” block. The partitions of one disk are added up; a volume on several disks (LVM, RAID, btrfs) and a ZFS pool have cards of their own; unused disks say “Not mounted”; bind mounts and the folders of Docker and containerd are counted once; network shares are not part of the totals, and one that does not answer does not stop the monitor. On a server everything is read from `/proc`, `/sys` and the SFTP extension `statvfs@openssh.com`, without commands, root or a new login; a server without the extension shows no page. On Windows there is a card for every drive letter. A disk temperature is shown where the kernel gives it to an ordinary user.
- **The bar under the terminal can be arranged** (the gear on the bar): what it shows, in which order and in which form; the disks are items of it too. What does not fit goes behind “…”, the fullest disks stay longest. The small charts now stand next to their numbers. The choice is kept when 1.10.0 is started on the same data.

**Fixed**
- **The monitor of “This computer” works with damaged Windows performance counters too.** On a computer whose list of counters is broken, Windows refuses them (`0xC0000BB8`), and the monitor showed no disks and no network, and no processor load or processes. Processor, frequency, disks, network and processes are now asked from Windows directly, without administrator rights; only the video card and the thermal zones still come from the counters. A disk now has its type (NVMe, SSD, HDD), model and capacity, on its page and on its card in “Disk space”; only connected hardware network adapters are listed; what cannot be read says “No data” instead of 0%. A network drive is called so in its card.
- **The monitor’s order and names.** CPU, Memory, Disk space, disks, network, video cards, Processes, the same by default in the column and in the bar (an order you arranged yourself is kept). Video cards are dark blue, from the theme. A Windows disk is “Disk 0 (C: D:)”; a video card and a network adapter carry their real names.
- **Network drives in the local explorer on Windows** could be opened but not gone into (their path turned into `/UNC/…`).
- **The “Show hidden files” button** had no picture.
- **Sizes are written with the decimal separator of the program’s language** (“6,5 GB”).
- **ZFS without udev.** A disk that may belong to a pool is no longer called “Not mounted” but “No data about used space”.
- **Windows data source** (Settings → Monitor, Windows only): Automatic, Direct calls or Performance counters for the figures of “This computer”, applied at once; the line below says which source is in use. A figure the chosen source does not give says “No data”, with the reason in its tooltip. The process list of the counters no longer mixes up processes of one name, disk activity is the time the disk is not idle, and unplugged adapters are not listed.
- **The size of a folder.** Space on a folder, or “Calculate size” in its menu, shows the size in the Size column of the file panels, for several selected folders each and in total. On a server `du -skx` runs over the login that is already open (built-in client); where commands cannot be run (SFTP only, the system `ssh`) the folder is walked over SFTP. Neither goes into other file systems, and links are not followed. The tooltip says which figure is shown: “Space used on disk” (`du`) or “Sum of file sizes” (a walk, and folders of this computer). It runs in the background; Esc, leaving the folder or closing the tab gives it up and ends `du` on the server; “at least …” means a part could not be read. A folder that cannot be counted says “Error”, the reason is in the tooltip and the log; a disk that gives nothing for 20 seconds is given up. Junctions and links are not followed, and files that are only in the cloud are not downloaded.

## 1.10.0 — 2026-12-22
A security fix for jump hosts, settings per folder and server, a built-in terminal as an alternative to the system `ssh`, `-J` for files and the monitor, lower memory use and many bug fixes. **Please update if you use jump hosts.**

**Security**
- **The saved password of a server could be given to its jump host** (versions 1.0.0–1.9.1). With `-J` in “Extra ssh arguments” and a jump host that asks for a password, the first password question is the jump host's, and both automatic ways of typing the saved password (askpass, and the expect mode for old `ssh`) answered it with the password of the TARGET; the user was then asked for the target's password. Checked on 1.0.0 and 1.9.1 with test servers: in both modes the jump host accepted a password nobody had typed (the test servers share one password; with different ones the jump host would have logged a failed login and could have recorded the password). A jump host that lets in a key only was not sent anything. The program itself could connect only when the target was also reachable directly (files and monitor did not use `-J` then). **If you used such a jump host with a saved password, change the password of the target server**, especially if the jump host is not fully under your control. Fixed in 1.10.0: the saved password is given only to a question that names the target (see “Jump hosts (`-J`) for the system ssh” below).
- The new jump host code of this version was hardened before release: the temporary stand-in folder of a connection has a random name and is private from the start, and cancelling a question ends the `ssh` of the hop as well.

**Fixed**
- **A settings file that cannot be read at the moment of a save** (locked by another program, no access) is no longer replaced by the defaults.
- **Light themes.** The focused input field had a hard-coded dark background (`#1f1f1f`) with dark text in light themes; hover and pressed states of buttons and fields, scroll bars, charts, the file-manager banner, folders, the progress bar and the multi-line paste window used dark-theme colours too. All of them now come from the theme (new variables `--btn-hover`, `--btn-press`, `--input-hover`, `--input-focus`, `--line-strong`, `--scroll`, `--chart-bg`, `--folder`, `--danger-soft`…). A new e2e test measures the text contrast in every field and button state in six themes.
- **A damaged `settings.json` no longer resets everything.** The file is read key by key: a key of the wrong type (or a cut-off file, a BOM, duplicate keys…) falls back to its default and is written to the log (the key name only, never the value); all other keys are kept. Unknown keys written by a newer version survive a save.
- **Several copies of the program no longer overwrite each other's data.** `settings.json` and `vault.bin` are written under an operating-system file lock (`<file>.lock`), after re-reading the file from disk and merging: settings per key, the vault per item (servers, notes and folders by id, scripts by name, the placement in folders by item). When two copies change the same item at the same time the last save wins and a notification names the item. Changes made by another copy are picked up when the window gets focus. If another copy changed the master password, the vault asks to be locked and unlocked again.
- **Translations of the backend messages.** 76 error and notification texts of the program core (key files, scripts, folders, notes, icons, extra ssh arguments, file sizes…) had no translation in any of the 7 catalogs; they are translated now. A message of the form “<what failed>: <system detail>” is translated up to the colon. `scripts/check-i18n.mjs` now also collects the messages from the Rust sources and fails when one is missing in a catalog or its `{n}` placeholders differ.
- **Jump hosts (`-J`) for SFTP and the monitor.** Until now `-J` in “Extra ssh arguments” worked only for the terminal (the system `ssh`); the file manager and the monitor connected directly and failed for a target behind a jump host. They now log in to every hop with the built-in client and open a `direct-tcpip` channel through it to the next node. Every hop is checked against the same `known_hosts` with the same dialogs (new key, changed key). A hop is logged in in the order none → key → password → keyboard-interactive: when the hop is a server saved in the vault (same host and port), with ITS saved password and key; otherwise with the key of the target (a hop that does not accept it asks the user for its own password). The saved password of the target is never sent to a hop. `user@host:port` and `[ipv6]:port`, several hops (`-J a,b`) and `-o ProxyJump=…` are understood. The field “Extra ssh arguments” is also shown for SFTP-only connections now. `ProxyCommand` is still used only by the terminal.

**Settings of folders and servers**
- **Layers.** Every setting is now a row of one table in the core (`crates/core/src/registry`: key, type, default, range, caption, section, where it may be overridden, when it takes effect). Values are resolved in layers: default → general settings → folders (nested, the nearest wins) → the server. May be overridden for a folder or a server: terminal colour scheme, font and its size, history (scrollback), cursor, transfer options (keep the modification time, offer to compress, drag-out limit) and the monitor interval. General only: language, program theme, path to ssh, updates, auto-lock, parallel transfers and everything else.
- **“Settings” tab in the window of a server and a “Folder settings” button on every folder.** Each value shows where it comes from (“Inherited from the folder “Production””, “Inherited from the general settings”, “Set here”); a button returns it to the inherited value; a section or everything can be reset at once. Open terminals follow a change at once (a size set for a server is not changed by the zoom of the terminal: the zoom then lasts for this terminal only).
- **Stored in a separate file `settings.v2.json`.** The overrides are keyed by the id of the folder or server; 1.9.x never opens this file, so it cannot lose them, and `settings.json` is not touched by them (checked by a test). Several copies of the program share it under the same file lock as `settings.json`; a file written by a newer version is left unchanged. The overrides of a deleted server or folder are deleted with it.
- **Search in Settings** over the captions, hints, keys and keywords of all settings, in the language of the interface; a result is edited at once and has its own “Reset to default”. Every tab has “Reset the section to defaults” (with a confirmation). The Save button now writes only what the form changed, so a value edited through the search is not overwritten.
- **Export and import of settings** (Settings → General): a JSON file with the general settings and the overrides of all folders and servers (never a password or key). Import shows a preview first — place, setting, old → new value, the entries that are refused and how many are already the same — and changes nothing until “Apply”; two modes: take the values of the file, or make the settings exactly like the file.
- **What the export file holds:** only settings, by the id of the folder or server — no addresses, user names, key paths, names of servers and folders, `ssh_path`, shell profiles, script names, the remembered tabs or the monitor columns (a test checks it with a server that has all of those).
- **Known behaviour:** the built-in editor keeps using the general colour scheme and font; a scheme or font set for a folder or server applies to terminals only.
- **A new terminal colour scheme “Red Alert”** (29 in all), made for the example below.
- **Example: a reddish terminal for “Production”.** Folders → create “Production” → drag the production servers into it → the button “Folder settings” on the folder → Terminal colour scheme “Red Alert” (and, if wanted, a larger font). Every server in that folder and its subfolders opens in red terminals; a server that needs something else sets its own value in its “Settings” tab.

**Built-in terminal**
- **Built-in terminal.** The terminal can run without the system `ssh`: a shell channel with a PTY on the connection of the session (russh), shown in the same xterm.js. The login, the host key question, passwords, keys, jump hosts and 2FA codes are the dialogs of the connection itself, answered once: a built-in terminal opens without a second login (a test counts the logins in the server log), and a second terminal of the same session shares it. Works on servers without SFTP, resizes the window, reports the exit code, passes UTF-8 byte for byte and does not balloon memory on 50 MB of output (the same tests as for the system `ssh`).
- **Setting “Terminal engine”**: Automatic / System OpenSSH / Built-in, in Settings → Security (and, as every overridable setting, in the Settings tab of a folder and of a server). Automatic takes the system OpenSSH when it is found (never the one of Git for Windows) and the built-in client when it is not. The key is kept in `settings.v2.json`, so 1.9.x never sees it.
- **Badge on the tab:** the active tab shows “OpenSSH” or “Built-in”; the other tabs have it in the tooltip, the vertical tab list shows it always.
- **“Duplicate terminal” works with the built-in client too.** Before it starts the shell, the terminal sends the environment variable `LC_D256_TERM=<random id>`; the shell is then found on the server through `/proc/<pid>/environ` over the SFTP of the same session, and the folder, foreground program and virtualenv are read exactly as for the system `ssh`. Several built-in terminals of one session do not mix (a test with three). If the server does not accept the variable (no `AcceptEnv LC_*`), has no `/proc` or no SFTP, the copy shows the output only, without an error (a test on the new test server `sshd-noenv`).

**Files and monitor through OpenSSH**
- **Settings “Files engine” and “Monitor engine”** (Automatic / System OpenSSH / Built-in), in Settings → Security and, like every overridable setting, in the Settings tab of a folder and of a server. The rules of Automatic are below. Both keys are kept in `settings.v2.json` (1.9.x never sees them; a test and an e2e check that `settings.json` has none).
- **Files through `ssh -s … host sftp`.** With the engine OpenSSH the file panel, transfers, the editor and the folder tree talk SFTP over the stdin/stdout of a system `ssh` process (same options as the terminal: the program's `known_hosts`, `StrictHostKeyChecking=yes`, keys, jump hosts and extra arguments; no console window on Windows). The password and the key passphrase reach `ssh` only through askpass, a key of the vault is staged in a private file that is removed when the session closes; questions (a wrong password, a 2FA code) are put to the user in the same dialog as the login. The process ends with the session (checked by counting processes). It needs OpenSSH 8.4 or newer (older ones are refused for SFTP with a message that names the built-in client).
- **Monitor through OpenSSH:** one long-lived `ssh -s sftp` process per session, started on the first sample and again after it dies; the samples read `/proc` through it. It never asks questions: a host that needs a code ends the process and the monitor reports it (use the built-in client for such hosts).
- **Per component.** The terminal, the files and the monitor each have their own engine; a folder or a server may override each. The tooltip of the tab badge names the clients of the files and the monitor.
- A server without SFTP reports the error of ssh for the files; the terminal still works.

**Rules of Automatic**
- **Automatic for files and monitor** is the system OpenSSH only when ALL of this holds: it is found, it is not the ssh of Git for Windows / MSYS / Cygwin, it is 8.4 or newer (the OpenSSH 8.1 of Windows 10 is not), the server was not noted as “asks for a code”, and the session can share one login (Linux/macOS with “One login” on). **On Windows Automatic is therefore the built-in client** (one login). In every other case too the built-in client is used, and the tooltip of the tab badge says why. The terminal in Automatic is still the system ssh when found (never the MSYS one). The ssh of Git for Windows is used only when its path is set in the settings. The search order is: the path in the settings → `data\OpenSSH\ssh.exe` (portable Win32-OpenSSH) → `System32\OpenSSH` → PATH.
- **The system ssh takes over when the built-in client cannot agree with the server.** If Automatic chose the built-in client for the files and the monitor, the terminal runs on the system ssh (8.4+ found) and the built-in login fails with a protocol error (no common algorithms), the files and the monitor are opened through the system ssh instead of failing. A terminal that was set to “Built-in” explicitly gets the first error, with no fallback. Tests for both rules.
- **A server that asked for a code gets the built-in client for files and monitor.** The program remembers (file `connection-hints.json`, unknown to 1.9.x) that logging in to a saved server needed an answer that is not a password; Automatic then uses the built-in client for the files and the monitor, so the code is asked once. The note is forgotten when a login no longer asks. Automatic also never makes a second login: when a part needs the built-in client anyway (for example the built-in terminal), the files and the monitor ride on that connection.
- **No built-in login when everything runs through OpenSSH.** The built-in client is used only if one of the three parts needs it. Otherwise the session has no built-in connection: only the host key is checked first with the built-in client (the usual question, the program's `known_hosts`) WITHOUT logging in. If it cannot (a server it does not negotiate with, jump hosts), the system ssh asks the same question itself through the same dialog and writes the key into the same `known_hosts`. A test counts the logins in the sshd log: as many as there are ssh processes. Errors of ssh (wrong password, refused key, network) are reported as connection errors, not as a half-open session.
- **One login for the system ssh of a session** (Linux/macOS, setting “One login for the system ssh of a session”, on by default): the files and the monitor ride on one login (`ControlMaster=auto`, `ControlPersist=10`, sockets in a private folder `d256cm-<user>` of the temporary folder). The terminal always has its own login, because the shell of a terminal is found by the TCP connection of its own ssh (Duplicate). The master ends by itself 10 seconds after the last user (a test checks that none is left).
- **“Additional OpenSSH arguments (for all servers)”** (Settings → Security, general only): added to every ssh process in front of the arguments of the server, checked like them (`-o`, `-J`, `-i`, `-L`… yes; `-F`, `-E`, `-S`… no). **An invalid value is not ignored:** the field shows the error while you type, Save is blocked, and the program refuses to store it (error `invalid`). Not part of the settings export.
- **“Duplicate terminal” does not make you wait.** The copy opens at once; the folder and the commands are read in the background (the shell of the source may not be on the server yet if you duplicate right after opening it: it is waited for up to 10 s) and typed into the copy when they arrive. If you already typed something in the copy, nothing is inserted; if the copy or the source tab is closed, the waiting ends. With a full-screen program in the source (`top`, `vim`…) the earlier output is not shown on top. Tests (Rust and e2e) for duplicating right after opening, typing in the copy and closing it. The race behind a rare failure of the BusyBox duplicate test was exactly this (Ctrl+Shift+D during the login of the source).
- **A single `known_hosts`** for the built-in client and the system ssh: a key accepted by one is trusted by the other (tests both ways).
- **Key of the vault for the SFTP process:** a private file in the program's staging folder (Unix: folder 0700, file 0600; Windows: access for the current user only through `icacls`), removed when the session closes, and everything in the staging folder is removed at every start (tests on Unix; the Windows rights are not tested here). The key is never in the arguments of ssh.
- Tests: transfers over the OpenSSH engine (progress, exact bytes of 24 MB both ways, cancel leaves nothing), a wrong password and a refused host key with everything on OpenSSH, the search order of ssh.

**Jump hosts (`-J`) for the system ssh (terminal, files, monitor)**
- **A generated `ssh_config` instead of a bare `-J`.** Every hop is its own `Host d256-hop-N` block with the program's `known_hosts`, the key of the connection and the policy of the target; the target keeps its arguments and `ssh` runs with `-F <file> -o ProxyJump=d256-hop-1,…` (OpenSSH hands the file to the process of every hop). Before, the hop processes read and wrote the user's `~/.ssh/known_hosts` and asked their host-key questions in the terminal. Now the key of a hop is asked in the program's dialog (under the hop's name and port) and written to the program's `known_hosts`; the `~/.ssh/known_hosts` of the user is not touched (tests compare it before and after). The file holds no secrets (names, ports, paths), is private (Unix 0600 in a 0700 folder, Windows: the current user only), is removed when the session ends, and everything left over is removed at the next start. Version 1.9.1 started `ssh -F none`, so it never read the user's `~/.ssh/config` either: nothing is lost.
- **The saved password of the target is never sent to a hop.** This was only true when a hop used a key: with a hop that asks for a password the first password prompt is the hop's, and both automatic ways of typing the saved password (askpass and the expect mode of old clients) took it. With jump hosts the saved password is now given only to a prompt that names the target (`user@host's password:`, `(user@host) Password:`); a hop's prompt, and a prompt that names nobody, go to the user (dialog or terminal). A test counts the failed passwords in the log of the hop. A consequence for old clients (expect mode): once the user typed the hop's password, nothing is typed automatically (the old safety rule), so the target's prompt is the user's too.
- **OpenSSH does not quote the `-F` path for a hop** (a path with a space breaks the hop). When the staging folder's path has a space or a non-ASCII letter, the key copy and the generated file of such a connection are kept in a private folder of the temporary folder (on Windows also `%ProgramData%`) whose path is plain; it has a random name, is created for the current user only, and is removed at the start and exit (the files of a connection with its session). If no such folder exists the connection says so.
- **The monitor behind a jump host that asks for a password**, without a shared login (Windows, or “One login” off): its `ssh` process asks nothing, so it now says that and names the built-in client for the monitor, instead of a general “could not start ssh”.
- Tests (`crates/devbridge/tests/jumps.rs`, run with OpenSSH 9.x, 8.2 and 7.9): one hop, two hops, paths with a space and Cyrillic, the generated file is private and has no secret, the command line has no `-J` and no password, `~/.ssh/known_hosts` unchanged, the keys are in the program's `known_hosts`, the host-key dialogs name the hop and the target, files, monitor and terminal on the system ssh through the chain, the file is gone after the session. Unit tests for the file and for the password policies.

**Memory**
- **Only the language in use is loaded.** The seven translation catalogs (about 70 kB each) were all in the main script; now each is its own file and only the chosen one is read. The editor (CodeMirror with all the syntax highlighters, ~780 kB) and the task-manager window of the monitor are loaded when a file, a script, a note or the detailed monitor is opened for the first time. The main script went from 2041 kB to 698 kB (the “larger than 2000 kB” warning of the build is gone).
- **WebGL only for the terminal on screen.** A terminal of a hidden tab gives its GPU context and glyph atlas back and takes a new one when it is shown again (with several tabs each used to keep its own).
- **History of a new installation is 5 000 lines** instead of 10 000 (a full history of 200 columns costs about 12 MB per terminal); the setting “History (lines)” is unchanged and an existing `settings.json` keeps its value.
- **Windows:** while the window is minimised the WebView2 memory target is **Low** (`ICoreWebView2_19`; on an older runtime nothing happens). Two direct dependencies for it, only for Windows and in the versions that were already in `Cargo.lock`: `webview2-com` and `windows-core`. WebView2 gets no extra command-line arguments.
- `scripts/measure-memory.ps1` (run by hand on Windows): the private memory of the program and of all its WebView2 processes for an empty window, one tab and five tabs → `memory-<label>.csv`.

**For developers**
- New test servers: `sshd-jump` (both networks, password and the test keys of `sshd-key`) and `sshd-inner` (only on the internal network `jumpnet`, its own password) — `docker compose up -d sshd-jump sshd-inner`.
- The test scripts share `scripts/env.sh`: the old app builds into its own directory (`~/.cache/d256tauri-target`) instead of the `/build` volume of the Rust rewrite, and `scripts/test-e2e.sh` works in the dev container as it is.
- The terminal tests failed when the Rust rewrite's screenshot capture had left `~/.hushlogin` and `~/.bash_aliases` in the home of `tester` on the long-lived `sshd-password` container (no coloured prompt, no “Last login”). `scripts/reset-sshd-state.sh` removes such debris; the test server's entrypoint does it at every start.
- A settings file that is not valid JSON is kept as `settings.json.bad` when the next save overwrites it.
- The settings registry and its store were ported from the Rust rewrite (branch `rust-ci`) with their 26 tests; here the global values stay in `settings.json`, written only by the old code path, and the store handles the folder and server layers. New RPC: `registry`, `layer_get`, `layer_set`, `layer_reset`, `settings_for`, `settings_reset`, `settings_export`, `settings_file_read`, `settings_import_preview`, `settings_import_apply`.
- **Windows job `windows-d4`** (`.github/workflows/windows-d4.yml`; runs on a push to the branch `1.10.0` and by hand): the real `ssh.exe` of Windows on ConPTY, both engines, key login, the rights of the staged key file, against the OpenSSH Server of the runner with a throw-away user. It is separate from the release workflow.
- **Old OpenSSH clients 8.2 and 7.9** (`scripts/oldssh.sh ubuntu2004|buster` builds them from the real Ubuntu 20.04 / Debian buster packages into the dev container; nothing is installed in the image): `crates/devbridge/tests/old_clients.rs` has 9 scenarios per client (expect mode and no password anywhere, two-factor with the code left in the terminal, key login, no saved password, files and monitor on the built-in client with the reason named, an explicit OpenSSH for files refused with the version, Duplicate, Cyrillic/space paths, a jump host: the target's password is never sent to the hop). `check-all.sh` runs both.
- **Terminal scenarios on both engines:** the built-in counterparts of the system-ssh scenarios were missing for the key of the vault, a key with a passphrase, a refused key falling back to the password, an unusable key path and a wrong saved password; they are added, and the matrix is at the head of the section in `crates/devbridge/tests/terminal.rs`. Not possible on the built-in engine: Duplicate after `su -` (the shell loses the marker variable).
- **Faster checks.** `check-all.sh` prints the time of every step. `scripts/check-fast.sh` (format, clippy of the Linux crates, i18n, TypeScript, core unit tests) takes about 5 seconds with a warm build (limit 2 minutes). The e2e suite runs its spec files in 3 parallel workers (every worker has its own ports): 3.6 minutes instead of 10; `E2E_WORKERS=1` gives the serial run. The terminal tests stay serial.

## 1.9.1 — 2026-12-20
Title bar with many tabs.

**Fixed**
- With many tabs the window buttons (minimise, maximise, close) were drawn over the last tabs and the “+” button, and the “d256 Shell” logo shrank onto two lines. The logo and the window buttons now always keep their room; the tabs first narrow (the title gets an ellipsis, the status dot and the close button stay), then the strip scrolls sideways with the mouse wheel (no scroll bar) with arrows at the edges. The active tab is always scrolled into view, “+” stays at the end of the visible strip, there is always a free area to drag the window by, and the full title of a tab is in its tooltip.

## 1.9.0 — 2026-12-13
Folders for structuring, drag and drop between the two panes, change of owner, restoring running scripts.

**Added**
- **Folders.** A new section (the folder button in the left rail) holds common folders with nesting. A folder can contain anything: servers, SFTP connections, terminal profiles, scripts and notes. Items are placed by dragging them with the mouse (onto a folder in the tree, or onto the rail button, which opens the section after a short rest) and taken out by dragging to the top of the tree; there is also a folder button in the menu of an item. Deleting a folder lifts its content to the parent. The structure is stored in the vault (older programs ignore it).
- **Drag and drop between the two panes of the SFTP manager** (copy, as with F5), in both directions, with a highlighted target folder.
- **Owner and group** of the selected files and folders (menu “Owner and group…”): a field with names suggested by the server, names or numbers, a check box “include everything inside the folders”. It works through SFTP, no command is run on the server; symbolic links are not touched. The server usually allows this only to its administrator.
- **Scripts come back after a restart.** A new check box in Settings (off by default) restores the scripts that were running when the program was closed, together with the remembered tabs. Finished scripts are not started again.

**Changed**
- The note in Settings says now that only local terminals are never started again by themselves.


The versioning scheme is described in [VERSIONING.md](VERSIONING.md).

## 1.8.0 — 2026-12-02
A private key can be kept inside the program, encrypted in the vault.

**Added**
- **The key in the vault.** In the server form (new or edit) the key can be **pasted** into the new text field or **read from a file** with “Load into the vault…”. The text of the key is stored in `vault.bin` together with the passwords and is encrypted with the master password; the file on disk is not needed any more (it can be deleted). The form never shows a stored key again (it says that one is stored; paste another to replace it; unticking “Use a private key” removes it). A key file chosen with “Browse…” still works as before (only the path is stored); a path and a pasted key never mix. The text is checked when saved (PuTTY `.ppk`, a public key and anything that is not a private key are explained); line ends and the final newline are fixed.
- “Test connection” uses a pasted key, or the stored one.

**Notes**
- SFTP reads the key from memory. The `ssh` program of a terminal needs a file, so the key is written to a private file **in the staging folder of the program** (`data/staging/`, mode 600; on Windows the access is limited to your user) when a terminal of that server starts and **removed when the terminal closes**; what is left after a crash is removed at the next start and at exit. Nothing is written to the system temporary folder.
- Older programs ignore the new vault field (`key_data`); a vault written by this version opens in older ones, without the key.

## 1.7.1 — 2026-12-02
**Fixed**
- **The Settings window: the buttons “Cancel / Save” floated over the list of colour schemes** (a long tab squeezed the form over its own button row). The window now has a fixed title, a fixed tab strip, a body that scrolls and a fixed button row, at any window size and on every tab; it is wider (700 px) for the cards. A test checks every tab at two window sizes.
- **Spacing:** one rhythm for the settings panels (headings, check boxes, notes, buttons), for the dialog titles and texts, wider dialogs for “Compress before sending?”, the unpack command and the restart question (the buttons no longer wrap onto a second line), a quieter header of the two panes of the SFTP manager.
- The compression offer says “Folders: N, files: M.” instead of the clumsy “1 folders and 0 files will be sent”.

## 1.7.0 — 2026-12-02
Themes for the program and the terminal, remembered tabs, folders sent as one archive.

**Added**
- **Program themes (15):** Windows Dark (the look of every earlier version), Graphite, Midnight, Nord, Dracula, Solarized Dark, Gruvbox, Forest, Rosé Pine, Tokyo Night, High contrast, Windows Light, Paper, Solarized Light, Ice. Settings → **Appearance**: a card with a small preview per theme; a click shows the theme at once, “Cancel” puts the saved one back. Options: **follow the system** (the light theme by day, the chosen dark one by night) and **take the colours from the terminal scheme** (the tabs, the panels and the accent follow the scheme).
- **Terminal colour schemes: 28** (five before, 23 new): Dracula, Nord, Gruvbox Dark / Light, Solarized Light, Monokai, Tokyo Night, Catppuccin Mocha / Latte, GitHub Dark / Light, Tomorrow Night, Material Ocean, Ayu Dark / Light, Everforest Dark, Rosé Pine, Zenburn, Cobalt2, Night Owl, Oceanic Next, Matrix, Amber. Cards with a strip of the colours and a search (“dark”, “light”, a name) in the same Appearance tab; the scheme applies to the open terminals on Save.
- **Remember the tabs, like a browser** (Settings → General → At start: “Start with a clean slate” or “Remember the tabs”; the default is a clean slate). Remembered: SSH sessions and SFTP managers of saved servers (the folder, the left folder of the manager and the **open files**), notes and scripts, in the same order, with the same active tab. A server is connected to **when its tab is opened for the first time**, not all at once: until then the tab is grey and says so (“Connect now” does it at once; a failed connection leaves the tab to try again). Local terminals and script runs are never started by themselves; a quick connection (not a saved server) cannot be restored. The list is written to `settings.json` while you work (a server id, titles, folders and file names; no secrets) and survives a lock and unlock of the vault. A deleted server is skipped. Switching to a clean slate forgets the list.
- **Folders and many files go as one tar.gz** (SFTP manager, **F5 from this computer to a server**): when the selection has a folder or 20 or more files and the terminal tab of that server is open, the program offers to pack it into one archive here, upload one file and then **type the unpack command into your own terminal** (`tar -xzf '…' -C '…' && rm -- '…'`; you see it and confirm it: the program itself runs nothing on the server). The archive is made in the temporary folder and removed afterwards; owners are not carried over, permissions and times are. “Do not offer again” and a check box in Settings → Files and SFTP switch the offer off. A move (F6), a single file, downloads and SFTP-only connections (no terminal) go as before.

**Changed**
- The scheme choice moved from the Terminal tab of Settings to the new **Appearance** tab; the colours of the program are variables that every theme sets.

**Security**
- `curve25519-dalek` updated to 5.1.0 (RUSTSEC-2026-0620, a transitive dependency of the SSH library).

**Notes**
- New libraries: `tar` and `flate2` (creating the archive only; no unpacking code in the program).
- Not included: progress of the compression (a message is shown), packing for downloads (the server cannot pack without a command).

## 1.6.1 — 2026-11-27
**Added**
- **SFTP-only connections.** A new section **SFTP** in the left rail (the fifth icon, an arrow up) lists connections made for files only: address, port, user, password or key and a start folder, like a session, but **no terminal is ever opened** for them and they do not appear among the sessions. A double click (or Enter, or the “Open” button) opens the SFTP manager of that server directly; “New SFTP connection” adds one (the “+” of the toolbar adds an SFTP connection while the SFTP section is open). Edit, duplicate, change icon and delete work as for sessions. The password is kept in the encrypted vault like every other one, and the host key is verified as always. In the manager F9 on the server side explains that there is no terminal.

**Compatibility**
- The kind of a connection is stored in `vault.bin` (`kind`; sessions are written exactly as before). Versions before 1.6.1 ignore it and would show an SFTP-only connection as a session (and drop the kind the next time they save the vault): use 1.6.1 or newer everywhere the same `data` folder is used.

## 1.6.0 — 2026-11-27
The SFTP manager: a two-pane file manager for a server, in a tab of its own.

**Added**
- **SFTP manager** (the “SFTP” toolbar button for the active SSH tab or the selected server, or “SFTP manager” in the menu of an SSH tab). Left: **this computer** with a tree of the drives and folders; right: **the server** with its tree. Each pane has the explorer list (name, owner, size, date, permissions on the server). The tab logs in on its own, but a saved server shares the live connection, so no second password or code is asked; closing the tab does not touch the SSH tab.
- **Standard file manager functions on both sides:** **F5** copies the selection of the active pane to the folder of the other pane (to the server or from it, with the usual “exists” questions), **F6** moves (the originals are deleted only after everything arrived), **F7** new folder, **F8** delete, **F2** rename, **F3 / F4** open a file in the built-in editor (as a pane of the same tab), **F9** the terminal (of this computer or of the server), **Alt+X** closes the tab, **Tab** switches the active pane, **Insert** selects and goes down, **Ctrl+A** selects all, typing the first letters of a name jumps to it. The same commands are in the context menu and in the function key bar under the panes (it can be hidden).
- **Selection summary** under every list: “Selected: 0 of 22,156,715 bytes · files: 0 of 3 · folders: 0 of 53”.
- **Status log** on top (“Reading the directory …”, “The listing of … is complete”, transfers, comparison). The lines state what happened and do not speak in the first person.
- **Transfer queue** at the bottom: “Queued files”, “Failed transfers” and “Successful transfers” with a progress bar and speed, cancel, retry, “Cancel all” and “Clear finished”.
- **Compare folders:** rows that exist on one side only are yellow, files of a different size red, the newer copy green.
- **Quick filter by name** in each pane.
- **Hide what you do not need:** the buttons “Log” and “Trees” of the manager (and the check boxes in Settings) hide the status log and the folder trees; the function key bar can be hidden in Settings. The choice is remembered.
- **Settings has tabs:** General, Terminal, Files and SFTP, Monitor, Security, About.

**Changed**
- **Deleting on this computer (in the manager and in the explorer of a local terminal) moves to the recycle bin / the trash folder** instead of deleting for good (Windows: the recycle bin; Linux: the freedesktop.org trash). The protection of the home folder and the system folders is unchanged. On a server a delete is still permanent and asked first.
- The auto-lock setting moved to the Security tab of Settings; the “About” button to the About tab.

**Notes**
- **Passwords stay encrypted.** The SFTP manager stores no password of its own: a saved server uses the password of the vault (`vault.bin`, Argon2id + XChaCha20-Poly1305), the connection is shared with the SSH tab, and nothing in `settings.json`, the log or the staging folder holds it. A test checks that the password is nowhere in the data folder in plain text, also after files were transferred.
- A pause button and a speed limit of the queue are not included (the transfer engine has neither); drag and drop between the panes is not included either (the explorer panes keep their own drag and drop).
- The recycle bin on Windows is the system call `SHFileOperationW`: it was compiled for Windows but could not be run during development; on Linux the trash was tested.

## 1.5.3 — 2026-11-24
**Added**
- **The menu of a tab (right click):** Restart, Duplicate, Rename, Close tab, Close other tabs, Close tabs to the right. It works on the tabs of the title bar and on the list of open tabs in the side panel.
- **Restart** (also Ctrl+Shift+R for the active tab): stops what runs in the terminal of the tab and starts it again **in the same tab**, in the same place. A script is read from its file again, so after editing a program one restart is enough. For an SSH tab only the terminal is opened anew on the same connection (the programs in it are interrupted); the explorer, the open files and the monitor stay. A tab with a finished program restarts at once; a running one asks first, with “Don't ask again” (Settings: “Ask before restarting a running tab”).
- **Duplicate** now also works for local terminals and script runs (Ctrl+Shift+D, the Duplicate button): a new tab with the same shell or script. For an SSH tab it is the live copy as before.

**Fixed**
- Events of a terminal that was stopped (by a restart) can no longer end or clear the new one.

**Security**
- Libraries updated to their patched releases after new advisories: `url` 2.5.9 (RUSTSEC-2026-0592) and `cookie` 0.18.3 (RUSTSEC-2026-0594). Neither was reachable in this program (no web server, no forking). `chrono` (RUSTSEC-2026-0543) is only marked unmaintained, has no fix and comes through the SFTP library: recorded as a known notice in `deny.toml`.

## 1.5.2 — 2026-11-17
**Changed**
- **Video cards are ticked one by one in the monitor column.** With several video cards (the real one plus idle or virtual adapters that Windows lists) one tick used to add a graph for every card. Now the list has a line per card (“GPU 3D · NVIDIA GeForce RTX 3090”, “Video memory · …”), so you can show one graph of one card. By default only the first, real card is shown. The plain “GPU 3D / CUDA / Video memory” entries saved by earlier versions mean the first card too; the first change of a video card line turns them into per-card choices.

**Fixed**
- The list of indicators was drawn with the labels below the check boxes and centred; it is one line per indicator again.

## 1.5.1 — 2026-11-16
**Fixed**
- **A right click on a tab (or on the title bar, or on an empty place) opened the web view's browser menu with “Reload”, and choosing it closed every tab and session.** The browser menu is no longer shown; the menus of the program (explorer, tabs of the terminal ...) work as before, and text fields and the editor keep the native menu for copy and paste. The reload keys (F5, Ctrl+R) of the web view are ignored too (F5 still refreshes the explorer, Ctrl+R still goes to the shell). With the terminal setting “Right click: menu” the terminal keeps the native menu, as that setting asks for.

## 1.5.0 — 2026-11-16
**Added**
- **Owner column in the file explorer of a server:** a new column between the name and the size shows the user that owns every file and folder (the tooltip shows `user:group`). Click the header to sort by it (folders stay first). SFTP only reports numeric ids, so the names are looked up in the server's `/etc/passwd` and `/etc/group` (two plain file reads, no command; read once per connection and again at most once a minute when an unknown id shows up). A user that only the server's directory service knows (LDAP ...) stays a number. The properties window shows the names too. When the panel is narrow the columns drop in this order: permissions, modified, and, below 300 px, the owner. The explorer of your own computer has no owner column.

## 1.4.2 — 2026-11-14
**Fixed**
- **The CUDA load did not match the Task Manager.** The program added the DirectCompute engines (`Compute_0` ...: a browser, a game, the desktop use them) to the real `Cuda` engine and showed the larger one, so “CUDA” showed a few percent while the Task Manager's “Cuda” graph was at 0%. Now only the `Cuda` engine is CUDA, as in the Task Manager; while no process uses CUDA there is no such engine and the load is 0%. Without the Windows counters (Linux with `nvidia-smi` only) the CUDA figure is still unknown and not offered.

## 1.4.1 — 2026-11-14
Far fewer requests to a server for the load monitor, and one connection for all tabs of a server.

**Changed**
- **The monitor asks the server for much less.** Before, every sample opened, read and closed seven `/proc` files, and the file channel read ahead 16 blocks per file, so one sample was well over a hundred SFTP requests. Now: (1) the monitor has its own light SFTP channel (a second channel of the same connection, no new login) that sends one read at a time; (2) the `/proc` files stay open and are re-read from the start, so a sample is about two requests per file instead of about twenty; (3) only the parts that are on screen are read: the bar needs processor, memory, load, uptime and network, the column only what you ticked, the full Monitor tab everything (the disks are not read while nobody looks at them); (4) `/proc/cpuinfo` (the biggest file) is read only every tenth sample for the clock speed. If a server does not allow a second channel, the main one is used; a file handle that stops answering is opened again by itself.
- **All tabs of one saved server share one connection.** A second (third ...) tab of a server you already have open no longer logs in again: no second password, key or 2FA code and no second SFTP session on the server; it only gets a session of its own on the live connection. Closing a tab closes the connection only with the last tab. A tab opened with a different password, a quick connection, or a connection that was lost log in as before.
- The terminal duplication reads its small files through the same light channel.

**Notes**
- Numbers (from reading the library, not measured on a network): about 130 requests per sample before; about 12 now with everything shown, about 10 for the bar alone and about 4 for a column with only processor and memory, and with no open or close in between.
- The terminal itself is still a separate `ssh` process: it logs in on its own, as before.

## 1.4.0 — 2026-11-13
One monitor per computer or server, not per tab; the column shows the indicators you tick.

**Changed**
- **A monitor belongs to a target, not to a tab.** Three tabs of one server, or three scripts running on this computer, no longer start three monitors: they share one source and one history, so the server (or your computer) is asked once, and a new tab shows data at once instead of an empty graph. Nobody on screen: nothing is polled, as before. When the last tab of a server is closed, its monitor stops.
- **The monitor column has a target selector.** The list at the top of the column offers “This computer” and every connected server; the column shows the chosen one in any tab. You can work on a server and keep the monitor of your own computer (ComfyUI and the like) next to the terminal. The bar under the terminal still shows the target of the tab. The choice is remembered (`settings.json`); “auto” (the default) means the target of the tab, and the column falls back to it when the chosen server is no longer connected.
- **The column shows ticked indicators, one below the other,** instead of switching between chips: CPU, Memory, GPU 3D, CUDA (Compute), Video memory, GPU temperature, CPU temperature, Disks, Network, Processes. The gear button at the top opens the list; only what the target can give is offered (a server has no video card and no process list). The choice is remembered **separately for this computer and for every server** (`monitor_cols` in `settings.json`); “Default set” brings the defaults back (this computer: CPU, Memory, GPU 3D, CUDA, Video memory; a server: CPU, Memory, Network).
- The “Monitor” tab (the full task manager) is unchanged and uses the same shared data.

**Notes**
- A quick connection (without a saved server) has a monitor of its own: there is nothing to match it with.
- CUDA is offered where the load comes from the Windows counters; with only `nvidia-smi` (Linux) there is no CUDA figure.

## 1.3.3 — 2026-11-12
**Changed**
- **The side sections behave alike:** in Terminals, Scripts and Notes (the lists and the cards of the home page) a single click only selects the item and a double click, or Enter, opens it, exactly like the sessions. Before, a click on a script ran it and a click on a note opened it. The row buttons (edit, run a copy, rename, icon, delete) work as before.

## 1.3.2 — 2026-11-11
**Changed**
- **Video card graph:** the CUDA (Compute) load is now filled like the 3D load and the other graphs, not only drawn as a line. A long generation at 99% or at 0% is visible at a glance.

## 1.3.1 — 2026-11-05
A fix for the release workflow; the program itself is unchanged.

**Fixed**
- The release job failed with "a release with the same tag name already exists" when the release had been created by hand before the workflow finished. It now adds the files to the existing release (`gh release upload --clobber`) and creates the release only when there is none.

## 1.3.0 — 2026-11-05
The monitor of this computer: a bar under local terminals, a column next to the terminal, the video card and the processes.

**Added**
- **Monitor of this computer:** a local terminal now has the same bar under it as an SSH session (processor, memory, disks, network, uptime, small graphs). A click opens the same task-manager tab as for servers, for your computer.
- **Video card:** 3D load, CUDA (Compute) load, Copy and Video engines, video memory (VRAM), temperature, power, fan and clock. On Windows the loads come from the performance counters “GPU Engine” and “GPU Adapter Memory” (the data of the Task Manager, any card, no extra programs); if `nvidia-smi` is installed (it comes with the NVIDIA driver) it adds temperature, power, fan, clock and the total VRAM. On Linux: `nvidia-smi` and, for AMD, sysfs. Several cards are listed separately. Without a video card or tool nothing about it is shown.
- **Processor temperature** when the system reports it (Windows thermal zones; Linux hwmon).
- **Processes:** a new “Processes” item shows the busiest processes with processor load, video load, video memory and memory (for example `python` of ComfyUI).
- **Monitor column to the right of the terminal**, in local **and SSH** tabs: the button at the right end of the bar folds and unfolds it, a splitter changes its width. The resources (CPU, Memory, GPU, Disk, Network, Processes) are chips at the top, the details of the chosen one are below, in a column. The “Monitor” tab stays as it was, both use the same data. (A server has no video card and no process list: SFTP cannot give them.)

**Notes**
- Everything is read on your own computer: performance counters, `/proc`, `/sys` and, when present, `nvidia-smi` (`D256SHELL_NVIDIA_SMI` can point to it) and `reg query` for the processor name. Nothing is sent anywhere. The refresh rate of the Monitor settings applies (the video card is asked at most once a second).
- The Windows counters were built and checked for compilation only; they could not be run on a real Windows computer with a video card during development.

## 1.2.1 — 2026-11-04
A fix for the GitHub Actions build; the program itself is unchanged.

**Fixed**
- The Windows unit test job failed in `paths::tests::xdg_locations`: that test checks Unix (XDG) paths, which are not absolute paths on Windows. It now runs on Unix only.

## 1.2.0 — 2026-11-04
Scripts: a choice of the encoding and encrypted storage; a check for new releases on GitHub.

**Added**
- **Encoding of a script:** the script editor (and any local text file opened from the explorer) has the encoding button at the bottom right, like the editor of remote files: the encoding is detected automatically (and shown), “Reread in this encoding” decodes the file again, “Save as this” converts it to another encoding, with an optional BOM. A character the chosen encoding cannot hold is named and nothing is written; bytes that do not decode ask for an encoding.

- **Update check:** at start the program asks GitHub (the public repository) whether a newer release exists and, if so, shows “Update X is available · Release page” in the status bar (it can be dismissed; a dismissed version is not announced again). Settings → Updates: switch the check off, or press “Check now”. It is **one HTTPS request** to `api.github.com` at most once a day, made by the UI; nothing about you is sent, nothing is downloaded or installed, only the release page of this repository can be opened. A missing network is silent at start.

**Changed**
- **Scripts written in the program are stored encrypted in the vault** (`vault.bin`, together with the passwords and notes) as exact file bytes, no longer as plain files in `data/scripts`. To run one, the program decrypts it into a private folder under `data/staging` for the time of the run; that copy is removed when the terminal tab is closed (and `staging` is emptied at every start and exit). Linked scripts (files that stay where they are) are unchanged.
- **Migration:** scripts that 1.1.x kept as files in `data/scripts` move into the vault automatically the first time the Scripts section is opened (a toast tells how many); a file is deleted only after the vault was saved. A name that is already taken gets a suffix (`name (2).sh`).

**Compatibility**
- Like notes, scripts in `vault.bin` are ignored by versions before 1.2 and would be dropped when those save the vault. Use 1.2.0 or newer everywhere the same `data` folder is used.

## 1.1.4 — 2026-11-04
Another fix for the GitHub Actions build; the program itself is unchanged.

**Fixed**
- The Windows jobs could not build the frontend: `npm ci` on Windows did not install the native packages of TypeScript 7, rolldown and lightningcss, because the lock file (made on Linux) lists only the Linux ones ("Unable to resolve @typescript/typescript-win32-x64"). The workflows now install the Windows packages at the exact versions of the lock after `npm ci` (nothing is saved to the lock file).

## 1.1.3 — 2026-11-04
A fix for the GitHub Actions build; the program itself is unchanged.

**Fixed**
- The Windows lint job failed on a test helper that is used only on Linux ("function tmp is never used"); it is now compiled only where it is used.
- The workflow steps of the Windows jobs now run in bash, which stops at the first failing command. PowerShell only checks the last command of a step, so a failing frontend build used to be hidden and showed up later as "frontendDist ../ui/dist does not exist". The build now also checks that ui/dist/index.html exists.

## 1.1.2 — 2026-11-03
Scripts behave like launchers, the side panel folds with one click, scripts can be renamed.

**Changed**
- **Scripts:** a click on a script now **runs** it, or, if it is already running, switches to its tab (a finished run is replaced by a new one). The row buttons are: Edit, Run a copy in a new tab, Rename, Change icon, Delete / Remove (Locate the file… for a missing link).
- **Terminals:** a shell in the list opens with a **double click** (like a session), a single click only selects it.
- **Local explorer:** a file opens as a pane of the same tab (“Terminal | file”), exactly like in an SSH tab, instead of a separate top tab.
- **Closing a local terminal** that is still running asks for confirmation, as for an SSH session (a finished one closes at once).
- **Side panel:** a click on the **active** icon of the left column folds or unfolds the panel; a click on another icon switches to that section and unfolds the panel.

**Added**
- **Rename scripts:** give a script any name (the file keeps its own name, shown underneath). The name is used in the lists, cards and tab titles. An empty name or the file name restores the default. Names are kept in `settings.json` (`script_names`), the script files are not touched.

## 1.1.1 — 2026-11-02
A file explorer for local terminals.

**Added**
- **Local explorer:** a local terminal tab now has the file explorer of **this computer** on its left, just like an SSH tab has the SFTP explorer: list with hidden files, breadcrumbs and the “..” row, create, rename, copy, cut, paste, delete, properties, drag and drop inside the panel. On Windows the root shows the drives. A text file opens in the built-in editor (encoding, BOM and line endings are kept) and is saved with Ctrl+S.
- Nothing is ever overwritten: a name clash is an error, a copy gets a new “name (copy)” name. The drive root, the home folder and the system folders cannot be deleted from the panel; a link is removed itself, never its target.
- Not offered in the local explorer (they make no sense on one computer): upload, download and permissions.

## 1.1.0 — 2026-11-02
One window for everything command-line: SSH sessions, local shells, scripts and notes, in eight languages.

**Added**
- **Languages:** English, Русский, Español, Deutsch, Français, Português (Brasil), 简体中文, 日本語. The default follows the system language; choose another in Settings → Language (applied at once). Messages from the program core are translated too. Catalogs are checked by `scripts/check-i18n.mjs` (every text in every language, same placeholders).
- **Terminals:** the left column has a new section. Local shells are found on the computer and open in tabs next to the SSH sessions: Windows PowerShell, PowerShell 7, Command Prompt, WSL distributions, Git Bash (Windows), bash/zsh/fish and the others from `/etc/shells` (Linux). Your own profiles (program, arguments, start folder) are added in the section. One shell can open at start (Settings → Open at start).
- **Scripts:** `.bat`, `.cmd`, `.ps1` and `.sh` files. Two ways to add one: write it in the built-in editor (saved as a file in `data/scripts`) or drop/choose a file: then only a **link** is stored and the file is never copied or modified by the list. A link whose file was moved is shown grey with “file not found”, and can be pointed to the new place or removed. “Run” opens a terminal tab with the right shell in the script's folder (nothing runs without a click). Encodings, BOM and line endings are kept as they are.
- **Notes:** any number of notes with any titles, saved automatically in the encrypted vault (`vault.bin`), together with the passwords.
- **Icons:** every session, shell, script and note can have its own icon (a built-in glyph or your own png/svg/jpg/webp/ico/gif image, copied into `data/icons`).
- **Tabs on the left:** Settings → Tabs → Left (vertical) moves the tab strip into the left column.

**Changed**
- The left column is now a section switcher (Sessions, Terminals, Scripts, Notes) and the home tab shows the cards of the chosen section.
- After the active tab is closed, the side panel is shown again.

**Compatibility**
- Notes are stored in `vault.bin`. Version 1.1.0 opens vaults from older versions, but older versions ignore the notes and would drop them the next time they save the vault. After starting to use notes, use 1.1.0 or newer everywhere the same `data` folder is used.

## 1.0.2 — 2026-10-31
The project is now released under the MIT license, and the whole program and repository are in English.

**Changed**
- License: instead of the "all rights reserved" notice (`COPYRIGHT`) the project is distributed under the **MIT** license (`LICENSE` file). The license is stated in the metadata (`Cargo.toml`, `package.json`, `PKGBUILD`), shipped in the Linux packages (tar.gz, deb, Arch) and shown in the About window.
- New English `README.md` for the repository: features, security, installation, building, versions, limitations, license.
- The release files for the `PKGBUILD` build now contain `LICENSE` instead of `COPYRIGHT`.
- **Language:** the user interface, messages from the core, tests, scripts and documentation are translated to English. Dates and numbers use the `en-US` format.

## 1.0.1 — 2026-10-28
A small improvement of the paste dialog.

**Changed**
- The paste confirmation dialog now contains an editable field: before pasting you can fix the text or remove an unwanted (dangerous) line. What remains in the field is pasted. The title and the character counter update as you edit, `Ctrl+Enter` pastes, empty text counts as cancel.
- The Arch release files now include `d256shell.desktop` and `COPYRIGHT`, needed by the `PKGBUILD` (`scripts/sync-github.sh`).

## 1.0.0 — 2026-10-28
First release. The program is called **d256 Shell** (during development the project was called Shellport).

- **Terminal** on top of the system `ssh` (ConPTY / PTY), automatic password entry through askpass, 2FA, tabs, search, paste with a warning, color schemes.
- **Password vault** protected by a master password (Argon2id + XChaCha20-Poly1305), host key verification, login with a private key (ed25519, RSA, ECDSA) with a passphrase.
- **SFTP explorer:** create, rename, copy, move, delete, permissions, transfer queue, drag-and-drop in both directions, safe file writes.
- **CodeMirror editor:** Ctrl+S straight to the server, conflict detection with a diff view, any encoding (Windows-1251, KOI8-R, UTF-16 …) with auto-detection and a choice of the saving encoding.
- **Server monitor** in the style of the Windows task manager: CPU per core, memory, disks, network; selectable refresh rate (down to 100 ms). Data is read from `/proc` and `/sys`; no commands are run on the server.
- **Terminal duplication** (Ctrl+Shift+D): a second live shell that repeats the folder, venv, `su` and the running program.
- **Platforms:** Windows 10/11 (x64) and Linux (Ubuntu/Debian, Arch, portable archive).
- Proprietary software: no license is granted, all rights reserved (see COPYRIGHT).
