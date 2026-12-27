# Security

d256 Shell stores server passwords, so please report vulnerabilities **privately**:
use the *Security → Report a vulnerability* tab of this repository, not public issues.

Include the version, OS, steps to reproduce and the impact. Do not attach real passwords, keys or the contents of the `data` folder.

What counts as a vulnerability: leaking passwords or keys (logs, command line, environment), bypassing the host key check,
running commands on the server without a user action (the one documented exception: on a server with an NVIDIA card the monitor runs `nvidia-smi` while its figures are on screen — a monitor tab, or a column or bar the card was added to; it is off in the bar by default), writing or deleting files outside the requested path.

## Known advisories of dependencies

- [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724) (`zbus` below 6.9.0, medium). **Linux only**: a local program can send a D-Bus message that cuts d256 Shell off from D-Bus (denial of service; no passwords or keys are involved). `zbus` comes in through `tauri-plugin-opener`, which has no release with the fixed version yet. The ID is ignored in `.cargo/audit.toml` until `zbus` 6.9.0 or newer can be used.
