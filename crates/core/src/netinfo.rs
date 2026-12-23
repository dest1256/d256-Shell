//! What the network adapters of a computer are (type, state, addresses), which of them the list of the monitor hides
//! by itself and which ones make up the total speed. The facts come from `/sys` and `/proc` (server and Linux, read
//! as files, nothing is executed) or from the IP Helper of Windows; the rules are the same for all of them.
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    #[default]
    Physical,
    Bridge,
    Docker,
    Virtual,
    Vpn,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Ethernet,
    Wifi,
    SwitchPort,
    CpuPort,
    Bridge,
    DockerBridge,
    Veth,
    Vlan,
    Bond,
    Tunnel,
    Vpn,
    Virtual,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Up,
    Down,
    /// A wired adapter with nothing plugged in.
    NoCable,
    /// A wireless adapter that is not connected.
    NoLink,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Adapter {
    pub name: String,
    /// Windows: the name of the connection ("Ethernet 2"); `name` is that of the adapter.
    pub label: Option<String>,
    pub group: Group,
    pub kind: Kind,
    pub state: State,
    pub speed_mbit: Option<i64>,
    pub ips: Vec<String>,
    pub mac: Option<String>,
    /// The bridge (or bond) this adapter is a port of.
    pub master: Option<String>,
    /// Left out of the list unless the user says otherwise.
    pub auto_hidden: bool,
    /// Part of the total speed.
    pub counted: bool,
    /// Its traffic also passes through another adapter of its own group (not added again in the sum of the group).
    pub under: bool,
}

/// Decide what is hidden and what is counted. `routes` are the adapters that carry a default route. Returns how the
/// total was made: `"route"` or `"physical"`.
pub fn finish(list: &mut [Adapter], routes: &BTreeSet<String>) -> &'static str {
    let groups: HashMap<String, (Group, Kind)> = list
        .iter()
        .map(|a| (a.name.clone(), (a.group, a.kind)))
        .collect();
    let by_route = list.iter().any(|a| routes.contains(&a.name));
    for a in list.iter_mut() {
        let route = routes.contains(&a.name);
        let master = a.master.as_ref().and_then(|m| groups.get(m));
        a.under = a.kind == Kind::CpuPort || master.is_some_and(|m| m.0 == a.group);
        a.counted = if by_route {
            route
        } else {
            // the port of a switch chip carries what its ports carry
            a.group == Group::Physical
                && a.kind != Kind::CpuPort
                && !master.is_some_and(|m| matches!(m.1, Kind::Bridge | Kind::DockerBridge))
        };
        let hidden = match a.group {
            Group::Docker | Group::Virtual | Group::Vpn => true,
            Group::Physical => a.state != State::Up,
            Group::Bridge => false,
        };
        // what the traffic of the machine goes out through is never hidden by itself (the only adapter of a container,
        // the WAN of a router)
        a.auto_hidden = hidden && !route;
    }
    if by_route {
        "route"
    } else {
        "physical"
    }
}

// ------------------------------------------------------------------ Windows

/// What Windows says about one adapter (IP Helper).
#[derive(Debug, Clone, Default)]
pub struct WinFacts {
    /// The description of the adapter.
    pub name: String,
    /// `IfType`: 6 wired, 71 wireless, 23 PPP, 131 tunnel, 53 proprietary virtual.
    pub if_type: u32,
    pub hardware: bool,
    /// `OperStatus` is up.
    pub up: bool,
    /// The media is disconnected (cable out, no wireless network).
    pub disconnected: bool,
}

/// Type and state of a Windows adapter.
pub fn windows(f: &WinFacts) -> (Group, Kind, State) {
    let n = f.name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    let (group, kind) = if f.if_type == 23
        || f.if_type == 131
        || (!f.hardware && has(&["vpn", "tap-", "wintun", "wireguard", "tunnel", "openvpn"]))
    {
        (Group::Vpn, Kind::Vpn)
    } else if !f.hardware && has(&["mac bridge", "network bridge"]) {
        (Group::Bridge, Kind::Bridge)
    } else if !f.hardware || has(&["virtualbox", "vmware"]) {
        (Group::Virtual, Kind::Virtual)
    } else if f.if_type == 71 {
        (Group::Physical, Kind::Wifi)
    } else {
        (Group::Physical, Kind::Ethernet)
    };
    let state = if f.up {
        State::Up
    } else if !f.disconnected || group != Group::Physical {
        State::Down
    } else if kind == Kind::Wifi {
        State::NoLink
    } else {
        State::NoCable
    };
    (group, kind, state)
}

/// Teredo, ISATAP and 6to4 keep a default route of IPv6 of their own that the traffic does not go out through.
pub fn transition_tunnel(name: &str) -> bool {
    let n = name.to_lowercase();
    ["teredo", "isatap", "6to4"].iter().any(|w| n.contains(w))
}

/// The performance counters write an adapter's name a little differently (brackets, `_` for `#` and `/`).
pub fn counter_key(name: &str) -> String {
    name.to_lowercase()
        .replace(['(', '['], "[")
        .replace([')', ']'], "]")
        .replace(['#', '/', '\\'], "_")
}

// ------------------------------------------------------------------ Linux

/// What the files of `/sys/class/net/<name>` say (each may be missing).
#[derive(Debug, Clone, Default)]
pub struct SysNet {
    pub name: String,
    /// The target of the link `/sys/class/net/<name>`.
    pub link: Option<String>,
    pub uevent: Option<String>,
    pub arp_type: Option<String>,
    pub ifindex: Option<String>,
    pub iflink: Option<String>,
    /// The target of the link `master`.
    pub master: Option<String>,
    pub wireless: bool,
    pub tun_flags: Option<String>,
    pub operstate: Option<String>,
    pub carrier: Option<String>,
    pub speed: Option<String>,
    pub address: Option<String>,
}

/// The files of `/proc/net` the addresses and the default routes come from.
#[derive(Debug, Clone, Default)]
pub struct ProcNet {
    pub route: Option<String>,
    pub ipv6_route: Option<String>,
    pub if_inet6: Option<String>,
    pub fib_trie: Option<String>,
}

/// A name from `/proc/net/dev` that may be put into a path.
pub fn safe_name(n: &str) -> bool {
    !n.is_empty()
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:@".contains(c))
        && !n.starts_with('.')
}

fn docker_bridge(name: &str) -> bool {
    name == "docker0"
        || name == "docker_gwbridge"
        || name
            .strip_prefix("br-")
            .is_some_and(|h| h.len() == 12 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn number(s: &Option<String>) -> Option<u32> {
    s.as_deref()?.trim().parse().ok()
}

/// The adapters of a Linux machine from the files; loopback is left out.
pub fn linux(sys: &[SysNet], proc_net: &ProcNet) -> (Vec<Adapter>, &'static str) {
    let devtype = |s: &SysNet| -> String {
        s.uevent
            .as_deref()
            .and_then(|u| u.lines().find_map(|l| l.strip_prefix("DEVTYPE=")))
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    // the adapter a switch chip hangs on: the ports of the switch name it as their link
    let conduits: BTreeSet<u32> = sys
        .iter()
        .filter(|s| devtype(s) == "dsa")
        .filter_map(|s| number(&s.iflink))
        .collect();
    let mut list: Vec<Adapter> = sys
        .iter()
        .filter(|s| s.name != "lo" && number(&s.arp_type) != Some(772))
        .map(|s| {
            let n = s.name.as_str();
            let dt = devtype(s);
            let arp = number(&s.arp_type).unwrap_or(1);
            let (index, iflink) = (number(&s.ifindex), number(&s.iflink));
            let virt = match &s.link {
                Some(l) => l.contains("/virtual/"),
                // no /sys: the name is all there is
                None => [
                    "veth", "docker", "br-", "virbr", "vnet", "tun", "tap", "wg", "ppp", "dummy",
                ]
                .iter()
                .any(|p| n.starts_with(p)),
            };
            let master = s
                .master
                .as_deref()
                .and_then(|m| m.rsplit('/').next())
                .map(str::to_string);
            let (group, kind) = if dt == "bridge" || (virt && docker_bridge(n)) {
                if docker_bridge(n) {
                    (Group::Docker, Kind::DockerBridge)
                } else if n.starts_with("virbr") {
                    (Group::Virtual, Kind::Bridge)
                } else {
                    (Group::Bridge, Kind::Bridge)
                }
            } else if n.starts_with("vnet") {
                (Group::Virtual, Kind::Virtual)
            } else if dt == "wireguard" || s.tun_flags.is_some() || arp == 65534 || arp == 512 {
                (Group::Vpn, Kind::Vpn)
            } else if dt == "dsa" {
                (Group::Physical, Kind::SwitchPort)
            } else if dt == "wlan" || s.wireless {
                (Group::Physical, Kind::Wifi)
            } else if !virt {
                let conduit = index.is_some_and(|i| conduits.contains(&i));
                let kind = if conduit {
                    Kind::CpuPort
                } else {
                    Kind::Ethernet
                };
                (Group::Physical, kind)
            } else if dt == "vlan" {
                (Group::Virtual, Kind::Vlan)
            } else if dt == "bond" {
                (Group::Virtual, Kind::Bond)
            } else if (768..=783).contains(&arp) || arp == 823 {
                (Group::Virtual, Kind::Tunnel)
            } else if n.starts_with("veth") || (dt.is_empty() && arp == 1 && index != iflink) {
                // one end of a pair: a container of Docker only when it is a port of a Docker network
                let docker = master.as_deref().is_some_and(docker_bridge);
                (
                    if docker {
                        Group::Docker
                    } else {
                        Group::Virtual
                    },
                    Kind::Veth,
                )
            } else {
                (Group::Virtual, Kind::Virtual)
            };
            let carrier = s.carrier.as_deref().map(str::trim);
            let operstate = s.operstate.as_deref().map(str::trim).unwrap_or_default();
            let state = if group == Group::Physical && carrier == Some("0") {
                if kind == Kind::Wifi {
                    State::NoLink
                } else {
                    State::NoCable
                }
            } else {
                match operstate {
                    "up" | "unknown" | "" => State::Up,
                    "dormant" => State::NoLink,
                    _ => State::Down,
                }
            };
            Adapter {
                name: n.to_string(),
                group,
                kind,
                state,
                // -1 (or unreadable) for virtual and down links
                speed_mbit: s
                    .speed
                    .as_deref()
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .filter(|v| *v > 0),
                mac: s
                    .address
                    .as_deref()
                    .map(|m| m.trim().to_string())
                    .filter(|m| !m.is_empty()),
                master,
                ..Default::default()
            }
        })
        .collect();
    let mut ips = addresses(proc_net);
    for a in &mut list {
        a.ips = ips.remove(&a.name).unwrap_or_default();
    }
    let by = finish(&mut list, &default_routes(proc_net));
    (list, by)
}

/// `/proc/net/route` rows: (adapter, destination, mask, flags). The numbers are written in the byte order of the machine.
fn routes4(text: &str) -> impl Iterator<Item = (&str, u32, u32, u32)> {
    text.lines().skip(1).filter_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let hex = |i: usize| u32::from_str_radix(f.get(i)?, 16).ok();
        Some((*f.first()?, hex(1)?, hex(7)?, hex(3)?))
    })
}

const UP: u32 = 0x1;
const REJECT: u32 = 0x200;

/// The adapters that carry a default route (IPv4 or IPv6).
pub fn default_routes(p: &ProcNet) -> BTreeSet<String> {
    let usable = |flags: u32| flags & UP != 0 && flags & REJECT == 0;
    let mut out: BTreeSet<String> = routes4(p.route.as_deref().unwrap_or_default())
        .filter(|(_, dst, mask, flags)| *dst == 0 && *mask == 0 && usable(*flags))
        .map(|r| r.0.to_string())
        .collect();
    for l in p.ipv6_route.as_deref().unwrap_or_default().lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() >= 10
            && f[0].bytes().all(|b| b == b'0')
            && f[1] == "00"
            && u32::from_str_radix(f[8], 16).is_ok_and(usable)
            && f[9] != "lo"
        {
            out.insert(f[9].to_string());
        }
    }
    out
}

/// Addresses per adapter: IPv4 first (the local addresses of `fib_trie`, matched to the connected routes), then the
/// IPv6 addresses that are not link-local.
pub fn addresses(p: &ProcNet) -> HashMap<String, Vec<String>> {
    let mut local: Vec<Ipv4Addr> = Vec::new();
    let mut last: Option<Ipv4Addr> = None;
    for l in p.fib_trie.as_deref().unwrap_or_default().lines() {
        let l = l.trim();
        if let Some(a) = l.strip_prefix("|-- ") {
            last = a.trim().parse().ok();
        } else if l.starts_with("/32 host LOCAL") {
            if let Some(a) = last.filter(|a| !a.is_loopback() && !local.contains(a)) {
                local.push(a);
            }
        }
    }
    local.sort();
    // connected networks: no gateway, a real mask
    let mut nets: Vec<(&str, u32, u32)> = routes4(p.route.as_deref().unwrap_or_default())
        .filter(|(_, _, mask, flags)| *mask != 0 && flags & 0x2 == 0)
        .map(|(n, dst, mask, _)| (n, dst, mask))
        .collect();
    nets.sort_by_key(|n| std::cmp::Reverse(n.2.count_ones()));
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let mut used = BTreeSet::new();
    for a in local {
        let raw = u32::from_ne_bytes(a.octets());
        // two adapters in one network: each route gives one address
        let fits = |i: &usize| raw & nets[*i].2 == nets[*i].1;
        let found = (0..nets.len())
            .find(|i| fits(i) && !used.contains(i))
            .or_else(|| (0..nets.len()).find(fits));
        if let Some(i) = found {
            used.insert(i);
            out.entry(nets[i].0.to_string())
                .or_default()
                .push(a.to_string());
        }
    }
    for l in p.if_inet6.as_deref().unwrap_or_default().lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() >= 6 && f[3] == "00" {
            if let Ok(a) = u128::from_str_radix(f[0], 16) {
                out.entry(f[5].to_string())
                    .or_default()
                    .push(Ipv6Addr::from(a).to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sys(name: &str, virt: bool, index: u32, iflink: u32, devtype: &str) -> SysNet {
        SysNet {
            name: name.into(),
            link: Some(format!(
                "../../devices/{}/net/{name}",
                if virt { "virtual" } else { "pci0000:00" }
            )),
            uevent: Some(if devtype.is_empty() {
                format!("INTERFACE={name}\n")
            } else {
                format!("DEVTYPE={devtype}\nINTERFACE={name}\n")
            }),
            arp_type: Some("1\n".into()),
            ifindex: Some(format!("{index}\n")),
            iflink: Some(format!("{iflink}\n")),
            operstate: Some("up\n".into()),
            carrier: Some("1\n".into()),
            ..Default::default()
        }
    }

    fn port(mut s: SysNet, master: &str) -> SysNet {
        s.master = Some(format!("../{master}"));
        s
    }

    const HEAD: &str = "Iface Destination Gateway Flags RefCnt Use Metric Mask MTU Window IRTT\n";

    fn default_via(name: &str) -> ProcNet {
        ProcNet {
            route: Some(format!(
                "{HEAD}{name} 00000000 0101A8C0 0003 0 0 0 00000000 0 0 0\n"
            )),
            ..Default::default()
        }
    }

    fn get<'a>(v: &'a [Adapter], n: &str) -> &'a Adapter {
        v.iter()
            .find(|a| a.name == n)
            .unwrap_or_else(|| panic!("{n}"))
    }

    fn counted(v: &[Adapter]) -> Vec<&str> {
        v.iter()
            .filter(|a| a.counted)
            .map(|a| a.name.as_str())
            .collect()
    }

    fn visible(v: &[Adapter]) -> Vec<&str> {
        v.iter()
            .filter(|a| !a.auto_hidden)
            .map(|a| a.name.as_str())
            .collect()
    }

    #[test]
    fn a_docker_server() {
        let mut files = vec![
            sys("lo", true, 1, 1, ""),
            sys("enp2s0", false, 2, 2, ""),
            sys("docker0", true, 3, 3, "bridge"),
            sys("br-0123456789ab", true, 4, 4, "bridge"),
            port(sys("veth1a", true, 5, 4, ""), "br-0123456789ab"),
            // an LXC container and a Kubernetes pod: veth that is not in a Docker network
            port(sys("veth2b", true, 6, 4, ""), "lxcbr0"),
            sys("cali123", true, 7, 3, ""),
            sys("lxcbr0", true, 8, 8, "bridge"),
            sys("virbr0", true, 9, 9, "bridge"),
            sys("wg0", true, 10, 10, "wireguard"),
            sys("dummy0", true, 11, 11, ""),
        ];
        files[9].arp_type = Some("65534".into());
        let (v, by) = linux(&files, &default_via("enp2s0"));
        assert_eq!(v.len(), 10, "no loopback");
        assert_eq!(by, "route");
        assert_eq!(counted(&v), ["enp2s0"]);
        assert_eq!(visible(&v), ["enp2s0", "lxcbr0"]);
        let g = |n: &str| (get(&v, n).group, get(&v, n).kind);
        assert_eq!(g("veth1a"), (Group::Docker, Kind::Veth));
        assert_eq!(g("veth2b"), (Group::Virtual, Kind::Veth));
        assert_eq!(g("cali123"), (Group::Virtual, Kind::Veth));
        assert_eq!(g("virbr0"), (Group::Virtual, Kind::Bridge));
        assert_eq!(g("wg0"), (Group::Vpn, Kind::Vpn));
        assert_eq!(g("dummy0"), (Group::Virtual, Kind::Virtual));
        assert!(get(&v, "veth1a").under, "its bridge is in the same group");
    }

    #[test]
    fn a_router_counts_the_wan_only_and_without_a_route_the_unbridged_hardware() {
        let mut files = vec![
            sys("eth0", false, 2, 2, ""),
            sys("eth1", false, 3, 3, ""),
            port(sys("lan1", false, 4, 2, "dsa"), "br-lan"),
            port(sys("lan2", false, 5, 2, "dsa"), "br-lan"),
            sys("br-lan", true, 6, 6, "bridge"),
            port(sys("phy0-ap0", false, 7, 7, "wlan"), "br-lan"),
        ];
        files[3].carrier = Some("0".into());
        files[3].operstate = Some("down".into());
        let (v, by) = linux(&files, &default_via("eth1"));
        assert_eq!(by, "route");
        assert_eq!(counted(&v), ["eth1"]);
        assert_eq!(get(&v, "eth0").kind, Kind::CpuPort);
        assert_eq!(get(&v, "lan1").kind, Kind::SwitchPort);
        assert_eq!(get(&v, "lan2").state, State::NoCable);
        assert_eq!(
            visible(&v),
            ["eth0", "eth1", "lan1", "br-lan", "phy0-ap0"],
            "br-lan is not Docker: its name is not 12 hex digits"
        );
        let (v, by) = linux(&files, &ProcNet::default());
        assert_eq!(by, "physical");
        assert_eq!(counted(&v), ["eth1"]);
    }

    #[test]
    fn the_only_adapter_of_a_container_stays_visible() {
        let (v, _) = linux(&[sys("eth0", true, 2, 9, "")], &default_via("eth0"));
        assert_eq!(get(&v, "eth0").group, Group::Virtual);
        assert_eq!(visible(&v), ["eth0"]);
        assert_eq!(counted(&v), ["eth0"]);
    }

    #[test]
    fn two_default_routes_are_added_and_reject_routes_of_ipv6_are_not_default() {
        let p = ProcNet {
            route: default_via("eth0").route,
            ipv6_route: Some(format!(
                "{z} 00 {z} 00 {z} ffffffff 00000001 00000000 00200200 lo\n{z} 00 {z} 00 fe800000000000000000000000000001 00000400 00000001 00000000 00000003 wwan0\n",
                z = "0".repeat(32)
            )),
            ..Default::default()
        };
        assert_eq!(
            default_routes(&p).into_iter().collect::<Vec<_>>(),
            ["eth0", "wwan0"]
        );
    }

    #[test]
    fn windows_adapters_by_type_and_state() {
        let f = |name: &str, if_type, hardware, up, disconnected| {
            windows(&WinFacts {
                name: name.into(),
                if_type,
                hardware,
                up,
                disconnected,
            })
        };
        assert_eq!(
            f("Intel(R) Wi-Fi 6E AX211", 71, true, false, true),
            (Group::Physical, Kind::Wifi, State::NoLink)
        );
        assert_eq!(
            f("Realtek PCIe GbE", 6, true, false, true),
            (Group::Physical, Kind::Ethernet, State::NoCable)
        );
        assert_eq!(
            f("Hyper-V Virtual Ethernet Adapter #2", 6, false, true, false).0,
            Group::Virtual
        );
        assert_eq!(
            f(
                "VirtualBox Host-Only Ethernet Adapter",
                6,
                true,
                true,
                false
            )
            .0,
            Group::Virtual
        );
        assert_eq!(
            f("TAP-Windows Adapter V9", 6, false, false, true),
            (Group::Vpn, Kind::Vpn, State::Down)
        );
        assert_eq!(f("WireGuard Tunnel", 53, false, true, false).0, Group::Vpn);
        assert!(transition_tunnel("Microsoft Teredo Tunneling Adapter"));
        assert!(!transition_tunnel("WireGuard Tunnel"));
        assert_eq!(
            counter_key("Intel(R) NIC #2"),
            counter_key("Intel[R] NIC _2")
        );
    }

    #[test]
    fn addresses_come_from_the_local_table_and_the_connected_routes() {
        let hex = |a: [u8; 4]| format!("{:08X}", u32::from_ne_bytes(a));
        let p = ProcNet {
            route: Some(format!(
                "{HEAD}eth0 {} 00000000 0001 0 0 0 {} 0 0 0\ndocker0 {} 00000000 0001 0 0 0 {} 0 0 0\n",
                hex([192, 168, 1, 0]),
                hex([255, 255, 255, 0]),
                hex([172, 17, 0, 0]),
                hex([255, 255, 0, 0]),
            )),
            fib_trie: Some(
                "Main:\n  |-- 192.168.1.20\n     /32 host LOCAL\n  |-- 192.168.1.255\n     /32 link BROADCAST\n  |-- 172.17.0.1\n     /32 host LOCAL\n  |-- 127.0.0.1\n     /32 host LOCAL\nLocal:\n  |-- 192.168.1.20\n     /32 host LOCAL\n"
                    .into(),
            ),
            if_inet6: Some(
                "fe800000000000000000000000000001 02 40 20 80 eth0\n20010db8000000000000000000000005 02 40 00 80 eth0\n"
                    .into(),
            ),
            ..Default::default()
        };
        let a = addresses(&p);
        assert_eq!(a["eth0"], ["192.168.1.20", "2001:db8::5"]);
        assert_eq!(a["docker0"], ["172.17.0.1"]);
    }
}
