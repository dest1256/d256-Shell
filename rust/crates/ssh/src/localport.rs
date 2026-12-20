//! Which local TCP port does the connection of a given `ssh` process use? The server shows that port to its login shell
//! in `SSH_CONNECTION` / `SSH_CLIENT`, which is how the terminal's shell is recognised on the server without running
//! anything there (see [`crate::context`]).
//!
//! With the built-in engine the port is known from the socket itself ([`crate::SshConnection`] has no socket of its
//! own on the application side, so [`local_port`] is used for the `ssh` process of the OpenSSH engine).

/// Local port of the established TCP connection of process `pid` to the remote port `remote_port`.
pub fn local_port(pid: u32, remote_port: u16) -> Option<u16> {
    #[cfg(windows)]
    {
        win::local_port(pid, remote_port)
    }
    #[cfg(target_os = "linux")]
    {
        linux::local_port(pid, remote_port)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (pid, remote_port);
        None
    }
}

/// Parse `/proc/net/tcp` (or `tcp6`): the local port of an ESTABLISHED socket whose inode is in `inodes` and whose
/// remote port is `remote_port`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn parse_proc_net_tcp(text: &str, inodes: &[u64], remote_port: u16) -> Option<u16> {
    for l in text.lines().skip(1) {
        let t: Vec<&str> = l.split_whitespace().collect();
        if t.len() < 10 || t[3] != "01" {
            continue;
        }
        let port = |s: &str| s.rsplit(':').next().and_then(|p| u16::from_str_radix(p, 16).ok());
        let (Some(local), Some(remote)) = (port(t[1]), port(t[2])) else {
            continue;
        };
        let inode: u64 = t[9].parse().unwrap_or(0);
        if remote == remote_port && inodes.contains(&inode) {
            return Some(local);
        }
    }
    None
}

#[cfg(target_os = "linux")]
mod linux {
    pub fn local_port(pid: u32, remote_port: u16) -> Option<u16> {
        let mut inodes = Vec::new();
        for e in std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?.flatten() {
            let Ok(t) = std::fs::read_link(e.path()) else {
                continue;
            };
            let t = t.to_string_lossy();
            let inode = t
                .strip_prefix("socket:[")
                .and_then(|s| s.strip_suffix(']'))
                .and_then(|i| i.parse().ok());
            if let Some(n) = inode {
                inodes.push(n);
            }
        }
        for f in ["/proc/net/tcp", "/proc/net/tcp6"] {
            if let Ok(text) = std::fs::read_to_string(f)
                && let Some(p) = super::parse_proc_net_tcp(&text, &inodes, remote_port)
            {
                return Some(p);
            }
        }
        None
    }
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
        MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};

    const ESTABLISHED: u32 = 5;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

    /// The table of all TCP connections of one address family (8-byte aligned buffer).
    #[allow(unsafe_code)]
    fn table(af: u32) -> Option<Vec<u64>> {
        let mut size = 0u32;
        // the first call reports the needed size; the table may grow between calls, so retry a few times
        for _ in 0..5 {
            let mut buf = vec![0u64; (size as usize).div_ceil(8)];
            // SAFETY: `buf` is at least `size` bytes long (the API said so) and 8-byte aligned; `size` is a valid
            // out-parameter; the function only writes into the buffer.
            let r =
                unsafe { GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, af, TCP_TABLE_OWNER_PID_ALL, 0) };
            match r {
                0 => return Some(buf),
                ERROR_INSUFFICIENT_BUFFER => continue,
                _ => return None,
            }
        }
        None
    }

    /// The port sits in the low 16 bits, in network byte order.
    fn port(v: u32) -> u16 {
        u16::from_be((v & 0xffff) as u16)
    }

    #[allow(unsafe_code)]
    pub fn local_port(pid: u32, remote_port: u16) -> Option<u16> {
        if let Some(t) = table(AF_INET as u32) {
            // SAFETY: the buffer was filled by GetExtendedTcpTable as a MIB_TCPTABLE_OWNER_PID; the rows are read
            // only up to `dwNumEntries`, checked against the buffer length.
            let rows: &[MIB_TCPROW_OWNER_PID] = unsafe {
                let tb = &*(t.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>());
                let max = (t.len() * 8).saturating_sub(4) / size_of::<MIB_TCPROW_OWNER_PID>();
                std::slice::from_raw_parts(tb.table.as_ptr(), (tb.dwNumEntries as usize).min(max))
            };
            for r in rows {
                if r.dwState == ESTABLISHED && r.dwOwningPid == pid && port(r.dwRemotePort) == remote_port {
                    return Some(port(r.dwLocalPort));
                }
            }
        }
        if let Some(t) = table(AF_INET6 as u32) {
            // SAFETY: as above, for the IPv6 table.
            let rows: &[MIB_TCP6ROW_OWNER_PID] = unsafe {
                let tb = &*(t.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>());
                let max = (t.len() * 8).saturating_sub(4) / size_of::<MIB_TCP6ROW_OWNER_PID>();
                std::slice::from_raw_parts(tb.table.as_ptr(), (tb.dwNumEntries as usize).min(max))
            };
            for r in rows {
                if r.dwState == ESTABLISHED && r.dwOwningPid == pid && port(r.dwRemotePort) == remote_port {
                    return Some(port(r.dwLocalPort));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 11111 1 0 100 0 0 10 0\n   1: AC130007:C350 AC130002:0016 01 00000000:00000000 00:00000000 00000000  1000        0 22222 1 0 20 4 28 10 -1\n   2: AC130007:C351 AC130003:0016 01 00000000:00000000 00:00000000 00000000  1000        0 33333 1 0 20 4 28 10 -1\n";

    #[test]
    fn finds_the_established_socket_of_the_process() {
        assert_eq!(parse_proc_net_tcp(TCP, &[22222], 22), Some(0xC350));
        assert_eq!(parse_proc_net_tcp(TCP, &[33333, 1], 22), Some(0xC351));
    }

    #[test]
    fn ignores_other_sockets_ports_and_states() {
        assert_eq!(parse_proc_net_tcp(TCP, &[11111], 22), None); // listening socket
        assert_eq!(parse_proc_net_tcp(TCP, &[22222], 2222), None); // other remote port
        assert_eq!(parse_proc_net_tcp(TCP, &[99999], 22), None); // not ours
        assert_eq!(parse_proc_net_tcp("", &[1], 22), None);
    }

    /// A real socket of this very process: connect to a listener of ours and find our local port from the table.
    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn finds_the_local_port_of_a_live_connection() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let remote = l.local_addr().unwrap().port();
        let c = std::net::TcpStream::connect(("127.0.0.1", remote)).unwrap();
        let _srv = l.accept().unwrap();
        // both ends belong to this process; the one whose remote port is the listener's is the client socket
        assert_eq!(
            local_port(std::process::id(), remote),
            Some(c.local_addr().unwrap().port())
        );
    }
}
