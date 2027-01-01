# Security

d256 Shell stores server passwords, so please report vulnerabilities **privately**:
use the *Security → Report a vulnerability* tab of this repository, not public issues.

Include the version, OS, steps to reproduce and the impact. Do not attach real passwords, keys or the contents of the `data` folder.

What counts as a vulnerability: leaking passwords or keys (logs, command line, environment), bypassing the host key check,
running commands on the server without a user action (the one documented exception: on a server with an NVIDIA card the monitor runs `nvidia-smi` while its figures are on screen — “Performance”, or a column or bar the card was added to; it is off in the bar by default; and while the task manager shows processes it reads them with a command of its own), ending or changing a process without a confirmation, or one other than the confirmed one, writing or deleting files outside the requested path.

## Task manager

- **Server.** While the task manager shows processes, one shell command reads `/proc` and `/etc/passwd`; it stops when the manager is hidden, when “Performance” is looked at (unless a properties window is open) or when the connection ends; nothing is installed or written on the server. With the system OpenSSH it uses the connection of the session and cannot log in by itself. Where no commands can be run, `/proc` is read over SFTP and actions are not offered.
- **Actions** (end, suspend, resume, signal, `nice`, cores) run only on your confirmation, with the rights of the user who logged in: no `sudo`, no password asked. Only digits reach the command line, and a process whose start time differs from the listed one is left alone.
- **Windows.** Direct system calls; no driver, no DLL injection, no writing into other processes. When Windows refuses an action, you may repeat it through the UAC prompt: a second copy of the program does that one described action and exits. It accepts it only when its parent is the program itself, and it has no access to passwords.
- Command lines that look as if they hold a password are hidden until you press “Show”.
- **Services and startup.** Listed only while their page is open. Changed only on your confirmation; names are checked against a fixed set of characters before they reach a command; no `sudo`. On Windows a refused change can be repeated through the UAC prompt: the helper accepts one of start, stop, restart or startup type of one service, or switching one startup entry off or on, and only from the program itself. Startup entries are never deleted: they are marked under `StartupApproved`, as Task Manager marks them.
- **Properties, network, disks.** Read only while on screen. On a server the same reading command answers: `/proc/<pid>` (including `environ`), `/etc/group`, `/proc/net`; nothing beyond the rights of the user. Variables are sent to the window as they are and hidden there; they are never written to disk or to a log. On Windows the environment and the working folder are read from the memory of the process (nothing written).

## Disk health (SMART)

- Read only when the page of one disk is opened, and at most once in ten minutes.
- **Server and local Linux.** One shell command runs what is installed: `smartctl -j -n standby -i -A -l devstat`, `nvme smart-log`, and `busctl` for what `udisks2` already has (it is not started and not asked to update). No `sudo`, no password, nothing installed or uploaded, no command of its own is sent to the disk, a sleeping disk is not woken.
- **Windows.** Storage requests on a handle opened without access rights; no administrator, no UAC prompt.
- Serial numbers are dropped where the answer is read; they are not shown and not written to a log.

## Who uses it

- Looking changes nothing: no handle of another process is closed, no file is opened for writing. It runs only when you ask.
- **Server.** Two shell commands read `/proc` (and `lsattr`, `stat`, `/proc/mounts` for the reason of a refusal); the paths are quoted. Where no commands can be run, `/proc` is read over SFTP. No `sudo`.
- **Windows.** The Restart Manager for files; for folders the handles (looked at through duplicates of our own, which are closed), working folders (read from the memory of the process, nothing written) and loaded modules.
- Closing and ending a program are the actions of the task manager, each with a confirmation.
