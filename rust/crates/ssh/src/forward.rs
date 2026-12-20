//! Port forwarding of the built-in engine (Stage 5 g): `-L` (local), `-R` (remote) and `-D` (dynamic, a SOCKS proxy) over
//! an established [`SshConnection`]. A forward lives as long as its [`Forward`] value (dropping it closes the listener and
//! the connections that go through it; for `-R` use [`Forward::close`] to also tell the server to stop listening).

use crate::connect::{Client, RemoteForwards, SshConnection};
use d256_core::sshargs::SshArgs;
use russh::client::{Handle, Msg};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

/// Why a forward could not be set up.
#[derive(Debug)]
pub enum ForwardError {
    /// The local address cannot be listened on (in use, no permission, bad address).
    Bind(String),
    /// The server refused the forward (`AllowTcpForwarding no`, `GatewayPorts`, port taken).
    Refused(String),
    /// Anything else (the connection is gone).
    Protocol(String),
}

impl std::fmt::Display for ForwardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bind(m) => write!(f, "Could not listen on the local port: {m}"),
            Self::Refused(m) => write!(f, "The server refused the port forwarding: {m}"),
            Self::Protocol(m) => write!(f, "SSH protocol error: {m}"),
        }
    }
}

impl std::error::Error for ForwardError {}

/// What a forward is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForwardKind {
    /// `-L`
    Local,
    /// `-R`
    Remote,
    /// `-D`
    Dynamic,
}

/// A running forward.
pub struct Forward {
    /// Which kind.
    pub kind: ForwardKind,
    /// `-L` / `-D`: the address listened on (with the real port when 0 was asked).
    pub local_addr: Option<SocketAddr>,
    /// `-R`: the port the server listens on (the real one when 0 was asked).
    pub remote_port: Option<u32>,
    task: Option<JoinHandle<()>>,
    remote: Option<(Arc<Handle<Client>>, String, u32, RemoteForwards)>,
}

impl Forward {
    /// Stop the forward. For `-R` the server is asked to stop listening too.
    pub async fn close(mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
        if let Some((h, addr, port, map)) = self.remote.take() {
            map.lock().unwrap_or_else(|e| e.into_inner()).remove(&port);
            let _ = h.cancel_tcpip_forward(addr, port).await;
        }
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
        if let Some((_, _, port, map)) = self.remote.take() {
            map.lock().unwrap_or_else(|e| e.into_inner()).remove(&port);
        }
    }
}

/// The address to listen on: nothing / `localhost` = loopback, `*` or empty = all interfaces.
fn bind_address(bind: Option<&str>) -> String {
    match bind {
        None | Some("localhost") => "127.0.0.1".to_owned(),
        Some("" | "*") => "0.0.0.0".to_owned(),
        Some(b) => b.to_owned(),
    }
}

async fn pipe<A, B>(mut a: A, mut b: B)
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
}

/// A connection the server opened for a `-R` forward: connect to the local destination and pipe.
pub(crate) fn serve_remote(channel: russh::Channel<Msg>, host: String, port: u16) {
    tokio::spawn(async move {
        if let Ok(tcp) = TcpStream::connect((host.as_str(), port)).await {
            let _ = tcp.set_nodelay(true);
            pipe(tcp, channel.into_stream()).await;
        }
        // not reachable: the channel is dropped = closed
    });
}

impl SshConnection {
    /// `-L [bind:]port:dest_host:dest_port`: listen locally, send every connection through the server to the destination.
    pub async fn forward_local(
        &self,
        bind: Option<&str>,
        port: u16,
        dest_host: &str,
        dest_port: u16,
    ) -> Result<Forward, ForwardError> {
        let (listener, addr) = listen(bind, port).await?;
        let handle = self.handle.clone();
        let dest = dest_host.to_owned();
        let task = tokio::spawn(async move {
            let mut conns = JoinSet::new();
            loop {
                let Ok((tcp, peer)) = listener.accept().await else {
                    break;
                };
                let (handle, dest) = (handle.clone(), dest.clone());
                conns.spawn(async move {
                    let _ = tcp.set_nodelay(true);
                    let Ok(ch) = handle
                        .channel_open_direct_tcpip(
                            dest,
                            u32::from(dest_port),
                            peer.ip().to_string(),
                            u32::from(peer.port()),
                        )
                        .await
                    else {
                        return;
                    };
                    pipe(tcp, ch.into_stream()).await;
                });
                while conns.try_join_next().is_some() {}
            }
        });
        Ok(Forward {
            kind: ForwardKind::Local,
            local_addr: Some(addr),
            remote_port: None,
            task: Some(task),
            remote: None,
        })
    }

    /// `-D [bind:]port`: a SOCKS4 / 4a / 5 proxy (CONNECT only, no login) whose connections go through the server.
    pub async fn forward_dynamic(&self, bind: Option<&str>, port: u16) -> Result<Forward, ForwardError> {
        let (listener, addr) = listen(bind, port).await?;
        let handle = self.handle.clone();
        let task = tokio::spawn(async move {
            let mut conns = JoinSet::new();
            loop {
                let Ok((tcp, peer)) = listener.accept().await else {
                    break;
                };
                let handle = handle.clone();
                conns.spawn(async move {
                    let _ = tcp.set_nodelay(true);
                    let mut tcp = tcp;
                    let Ok(req) = socks_accept(&mut tcp).await else {
                        return;
                    };
                    let opened = handle
                        .channel_open_direct_tcpip(
                            req.host,
                            u32::from(req.port),
                            peer.ip().to_string(),
                            u32::from(peer.port()),
                        )
                        .await;
                    match opened {
                        Ok(ch) => {
                            if socks_reply(&mut tcp, req.version, true).await.is_ok() {
                                pipe(tcp, ch.into_stream()).await;
                            }
                        }
                        Err(_) => {
                            let _ = socks_reply(&mut tcp, req.version, false).await;
                        }
                    }
                });
                while conns.try_join_next().is_some() {}
            }
        });
        Ok(Forward {
            kind: ForwardKind::Dynamic,
            local_addr: Some(addr),
            remote_port: None,
            task: Some(task),
            remote: None,
        })
    }

    /// `-R [bind:]port:dest_host:dest_port`: the server listens, every connection comes here and goes to the destination.
    /// `port` 0 lets the server choose (see [`Forward::remote_port`]).
    pub async fn forward_remote(
        &self,
        bind: Option<&str>,
        port: u16,
        dest_host: &str,
        dest_port: u16,
    ) -> Result<Forward, ForwardError> {
        let addr = match bind {
            None | Some("") => "localhost".to_owned(),
            Some(b) => b.to_owned(),
        };
        let real = self
            .handle
            .tcpip_forward(addr.clone(), u32::from(port))
            .await
            .map_err(|e| {
                if self.handle.is_closed() {
                    ForwardError::Protocol("Connection to the server lost.".into())
                } else {
                    ForwardError::Refused(e.to_string())
                }
            })?;
        let real = if real == 0 { u32::from(port) } else { real };
        self.remote_forwards
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(real, (dest_host.to_owned(), dest_port));
        Ok(Forward {
            kind: ForwardKind::Remote,
            local_addr: None,
            remote_port: Some(real),
            task: None,
            remote: Some((self.handle.clone(), addr, real, self.remote_forwards.clone())),
        })
    }

    /// Set up every forward of the arguments (`-L`, `-R`, `-D`). On the first failure the ones already made are closed.
    pub async fn apply_forwards(&self, args: &SshArgs) -> Result<Vec<Forward>, ForwardError> {
        let mut out = Vec::new();
        for f in &args.local {
            out.push(
                self.forward_local(f.bind.as_deref(), f.port, &f.dest_host, f.dest_port)
                    .await?,
            );
        }
        for f in &args.remote {
            out.push(
                self.forward_remote(f.bind.as_deref(), f.port, &f.dest_host, f.dest_port)
                    .await?,
            );
        }
        for d in &args.dynamic {
            out.push(self.forward_dynamic(d.bind.as_deref(), d.port).await?);
        }
        Ok(out)
    }
}

async fn listen(bind: Option<&str>, port: u16) -> Result<(TcpListener, SocketAddr), ForwardError> {
    let addr = bind_address(bind);
    let listener = TcpListener::bind((addr.as_str(), port))
        .await
        .map_err(|e| ForwardError::Bind(format!("{addr}:{port}: {e}")))?;
    let local = listener.local_addr().map_err(|e| ForwardError::Bind(e.to_string()))?;
    Ok((listener, local))
}

/// SOCKS protocol version of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SocksVersion {
    V4,
    V5,
}

/// What a SOCKS client asked for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SocksRequest {
    pub version: SocksVersion,
    pub host: String,
    pub port: u16,
}

async fn read_cstring<S: AsyncRead + Unpin>(s: &mut S, max: usize) -> std::io::Result<Vec<u8>> {
    let mut v = Vec::new();
    loop {
        let b = s.read_u8().await?;
        if b == 0 {
            return Ok(v);
        }
        if v.len() >= max {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        v.push(b);
    }
}

fn bad() -> std::io::Error {
    std::io::ErrorKind::InvalidData.into()
}

/// The handshake of a SOCKS4 / 4a / 5 client (CONNECT, no authentication).
pub(crate) async fn socks_accept<S: AsyncRead + AsyncWrite + Unpin>(s: &mut S) -> std::io::Result<SocksRequest> {
    match s.read_u8().await? {
        5 => {
            let n = s.read_u8().await?;
            let mut methods = vec![0u8; usize::from(n)];
            s.read_exact(&mut methods).await?;
            if !methods.contains(&0) {
                s.write_all(&[5, 0xFF]).await?;
                return Err(bad());
            }
            s.write_all(&[5, 0]).await?;
            let mut head = [0u8; 4];
            s.read_exact(&mut head).await?;
            if head[0] != 5 {
                return Err(bad());
            }
            let host = match head[3] {
                1 => {
                    let mut a = [0u8; 4];
                    s.read_exact(&mut a).await?;
                    std::net::Ipv4Addr::from(a).to_string()
                }
                3 => {
                    let n = s.read_u8().await?;
                    let mut d = vec![0u8; usize::from(n)];
                    s.read_exact(&mut d).await?;
                    String::from_utf8(d).map_err(|_| bad())?
                }
                4 => {
                    let mut a = [0u8; 16];
                    s.read_exact(&mut a).await?;
                    std::net::Ipv6Addr::from(a).to_string()
                }
                _ => {
                    s.write_all(&[5, 8, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
                    return Err(bad());
                }
            };
            let port = s.read_u16().await?;
            if head[1] != 1 {
                s.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?; // command not supported
                return Err(bad());
            }
            Ok(SocksRequest {
                version: SocksVersion::V5,
                host,
                port,
            })
        }
        4 => {
            let cmd = s.read_u8().await?;
            let port = s.read_u16().await?;
            let mut ip = [0u8; 4];
            s.read_exact(&mut ip).await?;
            let _user = read_cstring(s, 255).await?;
            let host = if ip[0] == 0 && ip[1] == 0 && ip[2] == 0 && ip[3] != 0 {
                String::from_utf8(read_cstring(s, 255).await?).map_err(|_| bad())? // SOCKS4a: a name
            } else {
                std::net::Ipv4Addr::from(ip).to_string()
            };
            if cmd != 1 {
                s.write_all(&[0, 0x5B, 0, 0, 0, 0, 0, 0]).await?;
                return Err(bad());
            }
            Ok(SocksRequest {
                version: SocksVersion::V4,
                host,
                port,
            })
        }
        _ => Err(bad()),
    }
}

/// The answer to a SOCKS request: success or "connection refused".
pub(crate) async fn socks_reply<S: AsyncWrite + Unpin>(s: &mut S, v: SocksVersion, ok: bool) -> std::io::Result<()> {
    let msg: &[u8] = match (v, ok) {
        (SocksVersion::V5, true) => &[5, 0, 0, 1, 0, 0, 0, 0, 0, 0],
        (SocksVersion::V5, false) => &[5, 5, 0, 1, 0, 0, 0, 0, 0, 0],
        (SocksVersion::V4, true) => &[0, 0x5A, 0, 0, 0, 0, 0, 0],
        (SocksVersion::V4, false) => &[0, 0x5B, 0, 0, 0, 0, 0, 0],
    };
    s.write_all(msg).await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn run(client: Vec<u8>) -> (std::io::Result<SocksRequest>, Vec<u8>) {
        let (mut a, mut b) = tokio::io::duplex(4096);
        b.write_all(&client).await.unwrap();
        let r = socks_accept(&mut a).await;
        drop(a);
        let mut out = Vec::new();
        let _ = b.read_to_end(&mut out).await;
        (r, out)
    }

    #[tokio::test]
    async fn socks5_with_a_name_an_ipv4_and_an_ipv6_address() {
        let mut m = vec![5, 1, 0, 5, 1, 0, 3, 11];
        m.extend_from_slice(b"example.com");
        m.extend_from_slice(&443u16.to_be_bytes());
        let (r, out) = run(m).await;
        assert_eq!(
            r.unwrap(),
            SocksRequest {
                version: SocksVersion::V5,
                host: "example.com".into(),
                port: 443
            }
        );
        assert_eq!(out, [5, 0]);
        let (r, _) = run(vec![5, 1, 0, 5, 1, 0, 1, 10, 0, 0, 7, 0, 80]).await;
        assert_eq!(r.unwrap().host, "10.0.0.7");
        let mut v6 = vec![5, 1, 0, 5, 1, 0, 4];
        v6.extend_from_slice(&std::net::Ipv6Addr::LOCALHOST.octets());
        v6.extend_from_slice(&22u16.to_be_bytes());
        assert_eq!(run(v6).await.0.unwrap().host, "::1");
    }

    #[tokio::test]
    async fn socks5_refuses_other_commands_and_methods_that_need_a_login() {
        let (r, out) = run(vec![5, 1, 0, 5, 2, 0, 1, 1, 2, 3, 4, 0, 80]).await; // BIND
        assert!(r.is_err());
        assert_eq!(&out[2..4], [5, 7]);
        let (r, out) = run(vec![5, 1, 2]).await; // only user/password offered
        assert!(r.is_err());
        assert_eq!(out, [5, 0xFF]);
    }

    #[tokio::test]
    async fn socks4_and_4a() {
        let mut m = vec![4, 1, 0x1F, 0x90, 1, 2, 3, 4];
        m.extend_from_slice(b"user\0");
        let r = run(m).await.0.unwrap();
        assert_eq!(
            (r.version, r.host.as_str(), r.port),
            (SocksVersion::V4, "1.2.3.4", 8080)
        );
        let mut m = vec![4, 1, 0, 80, 0, 0, 0, 1];
        m.extend_from_slice(b"\0host.example\0");
        assert_eq!(run(m).await.0.unwrap().host, "host.example");
        assert!(run(vec![4, 2, 0, 80, 1, 2, 3, 4, 0]).await.0.is_err()); // BIND
        assert!(run(vec![9]).await.0.is_err());
    }

    #[test]
    fn bind_addresses() {
        assert_eq!(bind_address(None), "127.0.0.1");
        assert_eq!(bind_address(Some("localhost")), "127.0.0.1");
        assert_eq!(bind_address(Some("*")), "0.0.0.0");
        assert_eq!(bind_address(Some("10.1.2.3")), "10.1.2.3");
    }
}
