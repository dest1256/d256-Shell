# Commands the program runs on a server

Files, the editor, properties and the graphs are read and written over SFTP: no command is run for them. The list
below is every place where the program does run a command of its own, over the SSH login of the session (the built-in
client or the system `ssh`). None uses `sudo`.

| What is run | Where it shows | When | Without it (switched off) |
|---|---|---|---|
| A reading `sh` script that stays running (`tasks_remote.rs`, `tasks::command`) | Task manager: processes, details, connections, files being written | While one of these pages is open | The same pages read `/proc` over SFTP, every 5 s; no actions |
| `smartctl` through a small `sh` script (`smart::script`) | Page of a disk: hours and data over the life of the disk | While the page is open, repeated now and then | "Running commands on this server is turned off." |
| Service list (`systemctl` or `/etc/init.d`, crontab) | Task manager: Services, Startup | While the page is open, every 5 s | The page says commands are off |
| Start, stop, restart a service; switch a startup entry on or off | Services, Startup | A button, after a confirmation | Not available |
| `kill`, `renice`, `taskset` (`ACT`) | End, close, suspend, resume, signal, priority, processor affinity | A button, after a confirmation | Not available |
| Search of open files (`holders_run.rs`) | "Who uses it" | A click | Read over SFTP: may not find everything; no ending from there |
| `du` (`dirsize::du_command`) | Size of folders | A click | The folders are walked over SFTP: slower |
| `nvidia-smi -l` (`servergpu.rs`) | Figures of an NVIDIA video card | While they are on screen | No figures; AMD and Intel cards are read from `/sys` |

Not commands of the program: the SFTP subsystem, and the terminal you open yourself (also its copy, where the program
types text into your new terminal after you have seen and confirmed it).

## "Allow running commands on servers"

Settings → Security, on by default; a server can answer for itself (Edit → Settings): as in the general settings,
allow, forbid. Turning it off asks for a confirmation. When it is off:

- none of the rows above is run, neither in the background nor on a click (`commands.rs`, one gate per connection);
- what is reading on the server at that moment is ended: the command is started under a watcher that ends its process
  group when its input is closed. A service action or a signal already sent is left to finish, so that a restart is not
  cut in the middle;
- open sessions follow at once, no reconnection is needed.

Checked against the sshd log of a test server by `crates/core/tests/commands.rs`.
