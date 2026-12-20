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

/// The addresses another device on the network can open to reach a server
/// listening on `listen`, as origins such as `http://192.168.1.20:8800`
/// (OPS-12 puts one in the pairing QR code). `outbound` is this machine's
/// address on its default route, used when the server listens on every
/// interface. Empty when no other device can reach it: loopback only, or
/// every interface with no usable network address.
pub fn reachable_origins(listen: SocketAddr, outbound: Option<IpAddr>) -> Vec<String> {
    let ip = if listen.ip().is_unspecified() {
        match outbound {
            Some(ip) => ip,
            None => return Vec::new(),
        }
    } else {
        listen.ip()
    };
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    };
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return Vec::new();
    }
    vec![format!("http://{}", SocketAddr::new(ip, listen.port()))]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> AddrClass {
        classify(s.parse().unwrap())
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

    #[test]
    fn origins_a_phone_can_reach() {
        let lan = Some("192.168.1.20".parse().unwrap());
        let o = |listen: &str, outbound| reachable_origins(listen.parse().unwrap(), outbound);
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
}
