//! Stage 5 (g): `-J` (jump hosts) and `-L` / `-R` / `-D` forwards of the built-in engine against the docker TEST servers
//! (never a real server). Run inside the dev container with `D256_SSH_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::*;
use d256_core::sshargs::{JumpSpec, SshArgs};
use d256_ssh::{ConnectError, ForwardError, ForwardKind, SshConnection};
use russh::ChannelMsg;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Run a command on the server and return what it printed.
async fn exec(c: &SshConnection, cmd: &str) -> String {
    let mut ch = c.open_session().await.unwrap();
    ch.exec(true, cmd).await.unwrap();
    let mut out = Vec::new();
    while let Some(m) = ch.wait().await {
        match m {
            ChannelMsg::Data { data } => out.extend_from_slice(&data),
            ChannelMsg::Eof | ChannelMsg::Close => break,
            _ => {}
        }
    }
    String::from_utf8_lossy(&out).trim().to_owned()
}

fn jump(host: &str) -> JumpSpec {
    JumpSpec {
        user: None,
        host: host.into(),
        port: 22,
    }
}

async fn connect(host: &str, jumps: Vec<JumpSpec>, kh: &std::path::Path) -> (SshConnection, std::sync::Arc<Calls>) {
    let (i, calls) = interaction(true, |p| {
        (p.kind == d256_ssh::PromptKind::Password).then(|| PASS.to_owned())
    });
    let mut p = params(host, Some(PASS), kh);
    p.jumps = jumps;
    let c = SshConnection::connect(p, i).await.unwrap();
    (c, calls)
}

/// The first field of `$SSH_CONNECTION`: the address the server sees the client at.
async fn client_addr(c: &SshConnection) -> String {
    exec(c, "echo $SSH_CONNECTION")
        .await
        .split(' ')
        .next()
        .unwrap_or("")
        .to_owned()
}

async fn banner(addr: std::net::SocketAddr) -> String {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let mut buf = [0u8; 8];
    tokio::time::timeout(Duration::from_secs(5), s.read_exact(&mut buf))
        .await
        .expect("banner timeout")
        .unwrap();
    String::from_utf8_lossy(&buf).into_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_host_changes_the_address_the_target_sees_and_gets_no_saved_password() {
    if !enabled() {
        return;
    }
    let kh = tmp("jump").join("known_hosts");
    let (direct, _) = connect("sshd-nosftp", vec![], &kh).await;
    let direct_addr = client_addr(&direct).await;
    let (via, calls) = connect("sshd-nosftp", vec![jump("sshd-password")], &kh).await;
    let via_addr = client_addr(&via).await;
    assert_ne!(direct_addr, via_addr, "the target sees the jump host, not us");
    // the jump host asked for its password (the saved one belongs to the target), the target did not ask
    let prompts = calls.prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1, "{prompts:?}");
    assert!(prompts[0].text.contains("sshd-password"), "{}", prompts[0].text);
    assert!(!prompts[0].saved_password_rejected);
    // both host keys were asked (one dialog each) and are on file
    let keys = calls.host_keys.lock().unwrap();
    let hosts: Vec<&str> = keys.iter().map(|k| k.host.as_str()).collect();
    // the target was trusted by the direct connection above (same known_hosts), so only the jump host asked
    assert_eq!(hosts, ["sshd-password"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chain_of_two_jumps_works() {
    if !enabled() {
        return;
    }
    let kh = tmp("chain").join("known_hosts");
    let (c, calls) = connect("sshd-nosftp", vec![jump("sshd-password"), jump("sshd-kbdint")], &kh).await;
    assert_eq!(exec(&c, "echo chained").await, "chained");
    assert!(
        calls.prompts.lock().unwrap().len() >= 2,
        "each hop asked for its own login"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreachable_jump_host_is_named_in_the_error() {
    if !enabled() {
        return;
    }
    let kh = tmp("badjump").join("known_hosts");
    let (i, _) = interaction(true, |_| Some(PASS.to_owned()));
    let mut p = params("sshd-password", Some(PASS), &kh);
    p.jumps = vec![jump("no-such-host.invalid")];
    let e = SshConnection::connect(p, i).await.err().expect("must fail");
    assert!(
        matches!(e, ConnectError::Jump(ref h, _) if h.starts_with("no-such-host.invalid")),
        "{e}"
    );
    assert!(e.to_string().starts_with("Jump host no-such-host.invalid:22:"), "{e}");
    assert_eq!(e.code(), "network");
    // a reachable jump host that cannot reach the target
    let (i, _) = interaction(true, |_| Some(PASS.to_owned()));
    let mut p = params("no-such-target.invalid", Some(PASS), &kh);
    p.jumps = vec![jump("sshd-password")];
    let e = SshConnection::connect(p, i).await.err().expect("must fail");
    assert!(
        e.to_string()
            .contains("could not open a connection to no-such-target.invalid:22"),
        "{e}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn local_forward_reaches_a_host_only_the_server_can_see() {
    if !enabled() {
        return;
    }
    let kh = tmp("local").join("known_hosts");
    let (c, _) = connect("sshd-password", vec![], &kh).await;
    // sshd-kbdint is not reachable by this name from outside the docker network, but the server sees it
    let f = c.forward_local(None, 0, "sshd-kbdint", 22).await.unwrap();
    assert_eq!(f.kind, ForwardKind::Local);
    let addr = f.local_addr.unwrap();
    assert!(addr.ip().is_loopback());
    assert_eq!(banner(addr).await, "SSH-2.0-");
    assert_eq!(banner(addr).await, "SSH-2.0-", "several connections");
    // the port is in use now
    let e = c
        .forward_local(None, addr.port(), "sshd-kbdint", 22)
        .await
        .err()
        .expect("bind fails");
    assert!(matches!(e, ForwardError::Bind(_)), "{e}");
    // closing frees it
    drop(f);
    tokio::time::sleep(Duration::from_millis(200)).await;
    TcpListener::bind(addr)
        .await
        .expect("the port is free after the forward is dropped");
}

#[tokio::test(flavor = "multi_thread")]
async fn local_forward_to_a_closed_port_closes_the_client_connection() {
    if !enabled() {
        return;
    }
    let kh = tmp("closed").join("known_hosts");
    let (c, _) = connect("sshd-password", vec![], &kh).await;
    let f = c.forward_local(None, 0, "127.0.0.1", 1).await.unwrap();
    let mut s = TcpStream::connect(f.local_addr.unwrap()).await.unwrap();
    let mut buf = [0u8; 1];
    let n = tokio::time::timeout(Duration::from_secs(5), s.read(&mut buf))
        .await
        .expect("closed in time");
    assert!(matches!(n, Ok(0) | Err(_)));
}

#[tokio::test(flavor = "multi_thread")]
async fn dynamic_forward_is_a_socks_proxy_for_names_addresses_and_socks4a() {
    if !enabled() {
        return;
    }
    let kh = tmp("socks").join("known_hosts");
    let (c, _) = connect("sshd-password", vec![], &kh).await;
    let f = c.forward_dynamic(None, 0).await.unwrap();
    let addr = f.local_addr.unwrap();
    // SOCKS5, a name that only the server resolves
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(&[5, 1, 0]).await.unwrap();
    let mut r = [0u8; 2];
    s.read_exact(&mut r).await.unwrap();
    assert_eq!(r, [5, 0]);
    let mut req = vec![5, 1, 0, 3, 11];
    req.extend_from_slice(b"sshd-kbdint");
    req.extend_from_slice(&22u16.to_be_bytes());
    s.write_all(&req).await.unwrap();
    let mut rep = [0u8; 10];
    s.read_exact(&mut rep).await.unwrap();
    assert_eq!(&rep[..2], [5, 0], "succeeded");
    let mut b = [0u8; 8];
    s.read_exact(&mut b).await.unwrap();
    assert_eq!(&b, b"SSH-2.0-");
    // SOCKS4a
    let mut s = TcpStream::connect(addr).await.unwrap();
    let mut req = vec![4, 1, 0, 22, 0, 0, 0, 1, b'u', 0];
    req.extend_from_slice(b"sshd-kbdint\0");
    s.write_all(&req).await.unwrap();
    let mut rep = [0u8; 8];
    s.read_exact(&mut rep).await.unwrap();
    assert_eq!(&rep[..2], [0, 0x5A]);
    s.read_exact(&mut b).await.unwrap();
    assert_eq!(&b, b"SSH-2.0-");
    // a refused destination is reported as "connection refused" (5), not as success
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(&[5, 1, 0]).await.unwrap();
    s.read_exact(&mut r).await.unwrap();
    s.write_all(&[5, 1, 0, 1, 127, 0, 0, 1, 0, 1]).await.unwrap(); // 127.0.0.1:1 on the server
    let mut rep10 = [0u8; 10];
    tokio::time::timeout(Duration::from_secs(5), s.read_exact(&mut rep10))
        .await
        .expect("answer in time")
        .unwrap();
    assert_eq!(rep10[0], 5);
    assert_eq!(rep10[1], 5, "connection refused");
    assert_eq!(f.kind, ForwardKind::Dynamic);
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_forward_brings_a_connection_from_the_server_to_a_local_listener() {
    if !enabled() {
        return;
    }
    let kh = tmp("remote").join("known_hosts");
    let (c, _) = connect("sshd-password", vec![], &kh).await;
    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let lport = local.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = local.accept().await {
            let _ = s.write_all(b"HELLO-R").await;
        }
    });
    let f = c
        .forward_remote(Some("127.0.0.1"), 0, "127.0.0.1", lport)
        .await
        .unwrap();
    assert_eq!(f.kind, ForwardKind::Remote);
    let port = f.remote_port.expect("the server chose a port");
    assert!(port > 0);
    let out = exec(
        &c,
        &format!("bash -c 'exec 3<>/dev/tcp/127.0.0.1/{port}; head -c 7 <&3'"),
    )
    .await;
    assert_eq!(out, "HELLO-R");
    f.close().await;
    // after close the server no longer listens
    let out = exec(
        &c,
        &format!("bash -c 'exec 3<>/dev/tcp/127.0.0.1/{port} && echo open || echo closed' 2>/dev/null"),
    )
    .await;
    assert!(out.ends_with("closed"), "{out}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_can_refuse_a_remote_forward() {
    if !enabled() {
        return;
    }
    let kh = tmp("refuse").join("known_hosts");
    let (c, _) = connect("sshd-password", vec![], &kh).await;
    // a port that is taken (the sshd itself listens on 22)
    let e = c
        .forward_remote(Some("127.0.0.1"), 22, "127.0.0.1", 80)
        .await
        .err()
        .expect("refused");
    assert!(matches!(e, ForwardError::Refused(_)), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn forwards_of_the_extra_arguments_are_all_set_up() {
    if !enabled() {
        return;
    }
    let kh = tmp("args").join("known_hosts");
    let (c, _) = connect("sshd-password", vec![], &kh).await;
    let args = SshArgs::parse("-L 0:sshd-kbdint:22 -D 0 -R 0:127.0.0.1:9").unwrap();
    let fs = c.apply_forwards(&args).await.unwrap();
    assert_eq!(
        fs.iter().map(|f| f.kind).collect::<Vec<_>>(),
        [ForwardKind::Local, ForwardKind::Remote, ForwardKind::Dynamic]
    );
    assert_eq!(banner(fs[0].local_addr.unwrap()).await, "SSH-2.0-");
}
