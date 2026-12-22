// SPDX-License-Identifier: AGPL-3.0-or-later

//! Address rules for outgoing requests to user-entered endpoints (SYS-15).
//! The server makes these requests on a user's behalf, so it must not become
//! a way to reach things only the server can reach.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddrClass {
    /// The open internet.
    Public,
    /// A home or office network (10/8, 172.16/12, 192.168/16, 100.64/10,
    /// fc00::/7). Local model servers live here.
    Private,
    /// This machine.
    Loopback,
    /// Never contacted: link-local (cloud metadata lives at 169.254.169.254),
    /// unspecified, multicast, broadcast and reserved ranges.
    Forbidden,
}

impl AddrClass {
    /// Reaching it needs an administrator's approval, because it is not on
    /// the public internet.
    pub fn is_internal(self) -> bool {
        matches!(self, AddrClass::Private | AddrClass::Loopback)
    }
}

pub fn classify(ip: IpAddr) -> AddrClass {
    match ip {
        IpAddr::V4(v4) => classify_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return classify_v4(v4);
            }
            classify_v6(v6)
        }
    }
}

fn classify_v4(ip: Ipv4Addr) -> AddrClass {
    let [a, b, ..] = ip.octets();
    if ip.is_loopback() {
        AddrClass::Loopback
    } else if ip.is_unspecified()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
        || a == 0
        // 240/4 reserved
        || a >= 240
    {
        AddrClass::Forbidden
    } else if ip.is_private() || (a == 100 && (64..128).contains(&b)) {
        AddrClass::Private
    } else {
        AddrClass::Public
    }
}

fn classify_v6(ip: Ipv6Addr) -> AddrClass {
    let first = ip.segments()[0];
    if ip.is_loopback() {
        AddrClass::Loopback
    } else if ip.is_unspecified() || ip.is_multicast() || (first & 0xffc0) == 0xfe80 {
        AddrClass::Forbidden
    } else if (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfec0 {
        AddrClass::Private
    } else {
        AddrClass::Public
    }
}

/// What kind of network an address of this machine is on. Orders the
/// addresses offered for pairing (OPS-12): a phone on the same Wi-Fi needs
/// the home network's address, and a machine with WSL, Hyper-V, Docker or
/// a VPN has several others that look just as valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NetKind {
    /// A home or office network a phone can join.
    Lan,
    /// A VPN or overlay such as Tailscale: works only for a phone on it too.
    Vpn,
    /// A network that lives inside this computer (WSL, Hyper-V, Docker,
    /// VirtualBox, VMware). A phone cannot reach it.
    Virtual,
}

/// One address of this machine, as the OS lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAddr {
    /// The adapter's name, such as `Wi-Fi`, `eth0` or `vEthernet (WSL)`.
    pub interface: String,
    pub ip: IpAddr,
}

/// An address a phone could open to reach this server.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Origin {
    /// Such as `http://192.168.1.20:8800`.
    pub url: String,
    /// The adapter it belongs to, when known.
    pub interface: Option<String>,
    pub kind: NetKind,
}

// Adapter names that mark a network inside this computer. Matched as
// lowercase substrings; Windows names Hyper-V and WSL adapters
// `vEthernet (...)`.
const VIRTUAL_NAMES: [&str; 9] = [
    "vethernet",
    "wsl",
    "hyper-v",
    "docker",
    "virtualbox",
    "vbox",
    "vmware",
    "vmnet",
    "podman",
];
// Linux bridge and container adapters, matched only as prefixes.
const VIRTUAL_PREFIXES: [&str; 6] = ["veth", "virbr", "lxc", "lxd", "cni", "br-"];
// VPN adapters: long names as substrings, short ones only as prefixes so
// that `wg` does not match inside an unrelated name.
const VPN_NAMES: [&str; 8] = [
    "tailscale",
    "zerotier",
    "wireguard",
    "openvpn",
    "nordlynx",
    "mullvad",
    "proton",
    "vpn",
];
const VPN_PREFIXES: [&str; 6] = ["wg", "tun", "tap", "utun", "zt", "ppp"];

/// The kind of network an adapter is on, from its name and address.
/// 100.64.0.0/10 is carrier-grade NAT space, which Tailscale uses.
pub fn net_kind(interface: &str, ip: IpAddr) -> NetKind {
    let name = interface.to_lowercase();
    if VIRTUAL_NAMES.iter().any(|v| name.contains(v))
        || VIRTUAL_PREFIXES.iter().any(|v| name.starts_with(v))
    {
        NetKind::Virtual
    } else if VPN_NAMES.iter().any(|v| name.contains(v))
        || VPN_PREFIXES.iter().any(|v| name.starts_with(v))
        || matches!(ip, IpAddr::V4(v4) if v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]))
    {
        NetKind::Vpn
    } else {
        NetKind::Lan
    }
}

/// Home routers hand out 192.168/16 most often, then 10/8; 172.16/12 is
/// where WSL, Hyper-V and Docker put their networks.
fn private_rank(ip: IpAddr) -> u8 {
    match ip {
        IpAddr::V4(v4) => match v4.octets() {
            [192, 168, ..] => 0,
            [10, ..] => 1,
            [172, b, ..] if (16..32).contains(&b) => 2,
            _ => 3,
        },
        IpAddr::V6(_) => 4,
    }
}

fn unmap(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}

/// The addresses another device on the network can open to reach a server
/// listening on `listen`, likeliest first (OPS-12 puts the first in the
/// pairing QR code and offers the rest). `outbound` is this machine's
/// address on its default route and `local` every address the OS lists;
/// both only matter when the server listens on every interface. Empty when
/// no other device can reach it: loopback only, or every interface with no
/// usable network address.
///
/// Order: home networks, then VPNs, then networks inside this computer.
/// Within a kind, the default route's address comes first, then 192.168,
/// 10 and 172.16 addresses. A virtual adapter that carries the default
/// route counts as a home network: a Hyper-V external switch wraps the
/// real network card that way.
pub fn reachable_origins(
    listen: SocketAddr,
    outbound: Option<IpAddr>,
    local: &[LocalAddr],
) -> Vec<Origin> {
    let usable = |ip: IpAddr| !matches!(classify(ip), AddrClass::Loopback | AddrClass::Forbidden);
    let url = |ip: IpAddr| format!("http://{}", SocketAddr::new(ip, listen.port()));
    if !listen.ip().is_unspecified() {
        let ip = unmap(listen.ip());
        if !usable(ip) {
            return Vec::new();
        }
        let interface = local
            .iter()
            .find(|a| unmap(a.ip) == ip)
            .map(|a| a.interface.clone());
        let kind = interface
            .as_deref()
            .map_or(NetKind::Lan, |i| net_kind(i, ip));
        return vec![Origin {
            url: url(ip),
            interface,
            kind,
        }];
    }
    let outbound = outbound.map(unmap).filter(|ip| ip.is_ipv4() && usable(*ip));
    let mut found: Vec<(Origin, IpAddr, bool)> = Vec::new();
    for a in local {
        let ip = unmap(a.ip);
        // A phone link to a bare IPv6 address is rarely what works on a home
        // network, and Windows does not take IPv4 on an IPv6 socket.
        if !ip.is_ipv4() || !usable(ip) || found.iter().any(|(_, seen, _)| *seen == ip) {
            continue;
        }
        let default_route = outbound == Some(ip);
        let mut kind = net_kind(&a.interface, ip);
        if default_route && kind == NetKind::Virtual {
            kind = NetKind::Lan;
        }
        found.push((
            Origin {
                url: url(ip),
                interface: Some(a.interface.clone()),
                kind,
            },
            ip,
            default_route,
        ));
    }
    if let Some(ip) = outbound
        && !found.iter().any(|(_, seen, _)| *seen == ip)
    {
        // The OS listing failed or left it out; the route still names it.
        found.push((
            Origin {
                url: url(ip),
                interface: None,
                kind: NetKind::Lan,
            },
            ip,
            true,
        ));
    }
    found.sort_by_key(|(o, ip, default_route)| (o.kind, !default_route, private_rank(*ip), *ip));
    found.into_iter().map(|(o, ..)| o).collect()
}

/// Whether an HTTP `Host` value (or URI authority) names this machine:
/// `localhost`, a `*.localhost` name, or a loopback address, with or without
/// a port.
///
/// A server that trusts loopback peers must also check this. With DNS
/// rebinding, a website's own name resolves to 127.0.0.1, so its pages
/// reach the server from a loopback peer while the browser treats them as
/// the website's origin. The `Host` header still carries the website's
/// name, which is how the server tells the two apart.
pub fn is_loopback_host(host: &str) -> bool {
    let host = host.trim();
    let name = if let Some(rest) = host.strip_prefix('[') {
        // [v6] or [v6]:port
        match rest.split_once(']') {
            Some((inner, tail)) if tail.is_empty() || valid_port(tail) => inner,
            _ => return false,
        }
    } else {
        match host.rsplit_once(':') {
            Some((name, port)) if valid_port(&format!(":{port}")) && !name.contains(':') => name,
            Some(_) => return false,
            None => host,
        }
    };
    let name = name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase();
    if name == "localhost" || name.ends_with(".localhost") {
        return true;
    }
    name.parse::<IpAddr>()
        .is_ok_and(|ip| classify(ip) == AddrClass::Loopback)
}

fn valid_port(tail: &str) -> bool {
    tail.strip_prefix(':')
        .is_some_and(|p| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> AddrClass {
        classify(s.parse().unwrap())
    }

    #[test]
    fn loopback_hosts() {
        for ok in [
            "localhost",
            "localhost:8800",
            "LocalHost:8800",
            "localhost.:8800",
            "app.localhost:8800",
            "127.0.0.1",
            "127.0.0.1:8800",
            "127.1.2.3:80",
            "[::1]",
            "[::1]:8800",
            "[::ffff:127.0.0.1]:8800",
        ] {
            assert!(is_loopback_host(ok), "{ok} should be accepted");
        }
        for bad in [
            "",
            "evil.example",
            "evil.example:8800",
            "localhost.evil.example:8800",
            "127.0.0.1.evil.example",
            "127.0.0.1.nip.io:8800",
            "192.168.1.5:8800",
            "0.0.0.0:8800",
            "[::]:8800",
            "::1",
            "[::1]x",
            "localhost:",
            "localhost:abc",
            "localhost:123456",
            "local host",
        ] {
            assert!(!is_loopback_host(bad), "{bad:?} should be refused");
        }
    }

    #[test]
    fn classes() {
        assert_eq!(c("127.0.0.1"), AddrClass::Loopback);
        assert_eq!(c("::1"), AddrClass::Loopback);
        assert_eq!(c("::ffff:127.0.0.1"), AddrClass::Loopback);
        assert_eq!(c("192.168.1.20"), AddrClass::Private);
        assert_eq!(c("10.0.0.5"), AddrClass::Private);
        assert_eq!(c("172.20.1.1"), AddrClass::Private);
        assert_eq!(c("100.100.1.1"), AddrClass::Private);
        assert_eq!(c("fd12::1"), AddrClass::Private);
        assert_eq!(c("169.254.169.254"), AddrClass::Forbidden);
        assert_eq!(c("::ffff:169.254.169.254"), AddrClass::Forbidden);
        assert_eq!(c("fe80::1"), AddrClass::Forbidden);
        assert_eq!(c("0.0.0.0"), AddrClass::Forbidden);
        assert_eq!(c("224.0.0.1"), AddrClass::Forbidden);
        assert_eq!(c("255.255.255.255"), AddrClass::Forbidden);
        assert_eq!(c("8.8.8.8"), AddrClass::Public);
        assert_eq!(c("2606:4700::1111"), AddrClass::Public);
        assert_eq!(c("172.32.0.1"), AddrClass::Public);
    }

    fn urls(origins: Vec<Origin>) -> Vec<String> {
        origins.into_iter().map(|o| o.url).collect()
    }

    fn la(interface: &str, ip: &str) -> LocalAddr {
        LocalAddr {
            interface: interface.into(),
            ip: ip.parse().unwrap(),
        }
    }

    #[test]
    fn origins_a_phone_can_reach() {
        let lan = Some("192.168.1.20".parse().unwrap());
        let o = |listen: &str, outbound| {
            urls(reachable_origins(listen.parse().unwrap(), outbound, &[]))
        };
        assert_eq!(o("127.0.0.1:8800", lan), Vec::<String>::new());
        assert_eq!(o("[::1]:8800", lan), Vec::<String>::new());
        assert_eq!(o("0.0.0.0:8800", lan), ["http://192.168.1.20:8800"]);
        assert_eq!(o("[::]:8800", lan), ["http://192.168.1.20:8800"]);
        assert_eq!(o("0.0.0.0:8800", None), Vec::<String>::new());
        assert_eq!(
            o("0.0.0.0:8800", Some("127.0.0.1".parse().unwrap())),
            Vec::<String>::new()
        );
        assert_eq!(o("10.0.0.5:9000", None), ["http://10.0.0.5:9000"]);
        assert_eq!(
            o("[fd00::5]:8800", None),
            ["http://[fd00::5]:8800"],
            "an IPv6 address needs brackets to be a valid link"
        );
    }

    #[test]
    fn kinds_from_adapter_names() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        assert_eq!(net_kind("Wi-Fi", ip("192.168.1.20")), NetKind::Lan);
        assert_eq!(net_kind("Ethernet 2", ip("10.0.0.4")), NetKind::Lan);
        assert_eq!(net_kind("eth0", ip("10.0.0.4")), NetKind::Lan);
        assert_eq!(
            net_kind("vEthernet (WSL (Hyper-V firewall))", ip("172.28.80.1")),
            NetKind::Virtual
        );
        assert_eq!(
            net_kind("vEthernet (Default Switch)", ip("172.17.0.1")),
            NetKind::Virtual
        );
        assert_eq!(net_kind("docker0", ip("172.17.0.1")), NetKind::Virtual);
        assert_eq!(
            net_kind("VirtualBox Host-Only Network", ip("192.168.56.1")),
            NetKind::Virtual
        );
        assert_eq!(
            net_kind("VMware Network Adapter VMnet8", ip("192.168.150.1")),
            NetKind::Virtual
        );
        assert_eq!(net_kind("Tailscale", ip("100.101.1.2")), NetKind::Vpn);
        assert_eq!(net_kind("tailscale0", ip("100.101.1.2")), NetKind::Vpn);
        assert_eq!(net_kind("wg0", ip("10.8.0.2")), NetKind::Vpn);
        assert_eq!(
            net_kind("unnamed", ip("100.101.1.2")),
            NetKind::Vpn,
            "CGNAT space is Tailscale's"
        );
    }

    #[test]
    fn a_windows_pc_with_wsl_tailscale_and_wifi_lists_wifi_first() {
        let local = [
            la("Loopback Pseudo-Interface 1", "127.0.0.1"),
            la("vEthernet (WSL (Hyper-V firewall))", "172.28.80.1"),
            la("vEthernet (Default Switch)", "172.17.32.1"),
            la("Tailscale", "100.101.1.2"),
            la("Ethernet", "169.254.10.3"),
            la("VirtualBox Host-Only Network", "192.168.56.1"),
            la("Wi-Fi", "192.168.1.20"),
            la("Wi-Fi", "fe80::1"),
            la("Wi-Fi", "fd00::20"),
        ];
        let got = reachable_origins(
            "0.0.0.0:8800".parse().unwrap(),
            Some("192.168.1.20".parse().unwrap()),
            &local,
        );
        let seen: Vec<_> = got.iter().map(|o| (o.url.as_str(), o.kind)).collect();
        assert_eq!(
            seen,
            [
                ("http://192.168.1.20:8800", NetKind::Lan),
                ("http://100.101.1.2:8800", NetKind::Vpn),
                ("http://192.168.56.1:8800", NetKind::Virtual),
                ("http://172.17.32.1:8800", NetKind::Virtual),
                ("http://172.28.80.1:8800", NetKind::Virtual),
            ],
            "link-local, loopback and IPv6 are left out"
        );
        assert_eq!(got[0].interface.as_deref(), Some("Wi-Fi"));
    }

    #[test]
    fn the_default_route_wins_within_a_kind_and_lifts_an_external_switch() {
        let local = [la("Ethernet", "10.0.0.4"), la("Wi-Fi", "192.168.1.20")];
        let got = urls(reachable_origins(
            "0.0.0.0:8800".parse().unwrap(),
            Some("10.0.0.4".parse().unwrap()),
            &local,
        ));
        assert_eq!(got, ["http://10.0.0.4:8800", "http://192.168.1.20:8800"]);
        let got = urls(reachable_origins(
            "0.0.0.0:8800".parse().unwrap(),
            None,
            &local,
        ));
        assert_eq!(got, ["http://192.168.1.20:8800", "http://10.0.0.4:8800"]);

        let local = [
            la("vEthernet (External)", "192.168.1.20"),
            la("vEthernet (WSL)", "172.28.80.1"),
        ];
        let got = reachable_origins(
            "0.0.0.0:8800".parse().unwrap(),
            Some("192.168.1.20".parse().unwrap()),
            &local,
        );
        assert_eq!(got[0].kind, NetKind::Lan);
        assert_eq!(got[0].url, "http://192.168.1.20:8800");
    }

    #[test]
    fn a_vpn_default_route_does_not_push_the_home_network_down() {
        let local = [la("Wi-Fi", "192.168.1.20"), la("NordLynx", "10.5.0.2")];
        let got = urls(reachable_origins(
            "0.0.0.0:8800".parse().unwrap(),
            Some("10.5.0.2".parse().unwrap()),
            &local,
        ));
        assert_eq!(got, ["http://192.168.1.20:8800", "http://10.5.0.2:8800"]);
    }

    #[test]
    fn a_specific_listen_address_names_its_adapter() {
        let local = [la("Wi-Fi", "192.168.1.20")];
        let got = reachable_origins("192.168.1.20:8800".parse().unwrap(), None, &local);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].interface.as_deref(), Some("Wi-Fi"));
    }
}
