//! The switch "Allow running commands on servers" of one connection. Every place that starts a command on a server
//! asks it first (see `docs/COMMANDS.md`); what already runs ends when it is turned off.
use crate::dirsize::quote;
use crate::sftp::conn::SftpConnection;

/// `$1`: the command. Its input is closed (the switch, a lost connection): the command and what it started end. A
/// server may not pass signals on, but every command has a process group of its own.
const WATCHED: &str = "exec 3<&0; sh -c \"$1\" 3<&- </dev/null & s=$!; \
                       { cat <&3 >/dev/null; kill -TERM 0; } >/dev/null 2>&1 & w=$!; \
                       wait $s; r=$?; kill $w 2>/dev/null; exit $r";

/// `command` so that closing its channel ends it. Only for commands that read: a change the user confirmed must not be
/// cut in the middle (a service half way through its restart).
pub(crate) fn watched(command: &str) -> String {
    format!("sh -c {} d256-run {}", quote(WATCHED), quote(command))
}

impl SftpConnection {
    pub fn commands_allowed(&self) -> bool {
        *self.commands.borrow()
    }

    /// Turned off: what the program runs on the server is ended at once.
    pub async fn set_commands(&self, allowed: bool) {
        if self.commands.send_replace(allowed) == allowed {
            return;
        }
        // the reading command of the task manager and `nvidia-smi` start anew (or not at all) at the next sample
        self.tasks_stop().await;
        self.monitor_gpu_stop().await;
    }

    /// Returns when commands are turned off.
    pub(crate) async fn forbidden(&self) {
        let mut switch = self.commands.subscribe();
        let _ = switch.wait_for(|on| !on).await;
    }
}
