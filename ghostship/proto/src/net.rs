//! Network rules both Bottleship and Ghostship share.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Whether an address is on the public internet. Everything else (home
/// networks, loopback, link-local, shared, documentation, benchmarking,
/// multicast, reserved, and the tunnelling prefixes that can hide one of
/// those) is refused.
///
/// IPv4-mapped (`::ffff:a.b.c.d`) and NAT64 (`64:ff9b::/96`) addresses are
/// judged by the IPv4 address inside them. IPv6 is an allow-list: only
/// `2000::/3` passes, minus the special ranges inside it.
pub fn on_internet(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4_on_internet(v4),
        IpAddr::V6(v6) => v6_on_internet(v6),
    }
}

fn v4_on_internet(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        // 0.0.0.0/8: "this network".
        || a == 0
        // 100.64.0.0/10: shared address space.
        || (a == 100 && (b & 0xc0) == 64)
        // 192.0.0.0/24: protocol assignments.
        || (a == 192 && b == 0 && c == 0)
        // 198.18.0.0/15: benchmarking.
        || (a == 198 && (b & 0xfe) == 18)
        // 240.0.0.0/4: reserved.
        || a >= 240)
}

fn v6_on_internet(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    // NAT64 (64:ff9b::/96): judged by the IPv4 address in the last 32 bits.
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        let [a, b] = s[6].to_be_bytes();
        let [c, d] = s[7].to_be_bytes();
        return v4_on_internet(Ipv4Addr::new(a, b, c, d));
    }
    // Only global unicast (2000::/3). This also drops 64:ff9b:1::/48 (local
    // NAT64), loopback, unspecified, unique-local, link-local and multicast.
    if (s[0] & 0xe000) != 0x2000 {
        return false;
    }
    !(
        // 2001::/23: Teredo, benchmarking (2001:2::/48), ORCHID, and so on.
        (s[0] == 0x2001 && s[1] < 0x0200)
        // 2001:db8::/32: documentation.
        || (s[0] == 0x2001 && s[1] == 0x0db8)
        // 2002::/16: 6to4.
        || s[0] == 0x2002
        // 3fff::/20: documentation.
        || (s[0] == 0x3fff && (s[1] & 0xf000) == 0)
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn addresses_on_and_off_the_internet() {
        let yes = [
            "1.1.1.1",
            "8.8.8.8",
            "192.31.196.1",
            "2606:4700::1111",
            "2001:4860:4860::8888",
            "64:ff9b::808:808",
            "::ffff:1.1.1.1",
            // Just outside each range's edge.
            "100.128.0.0",
            "100.63.255.255",
            "198.20.0.0",
            "198.17.255.255",
            "2001:200::1",
            "3fff:1000::1",
        ];
        let no = [
            // Just inside each range's edge.
            "100.64.0.0",
            "100.127.255.255",
            "198.18.0.0",
            "198.19.255.255",
            "2001:1ff::1",
            "3fff:fff::1",
            "192.168.104.1",
            "172.16.0.1",
            "192.168.1.1",
            "127.0.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.1.2.3",
            "192.0.0.8",
            "192.0.0.9",
            "192.0.2.1",
            "198.51.100.1",
            "203.0.113.1",
            "198.18.0.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "::7f00:1",
            "::ffff:127.0.0.1",
            "64:ff9b::7f00:1",
            "64:ff9b:1::1",
            "fc00::1",
            "fd00::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
            "100::1",
            "5f00::1",
            "2001::1",
            "2001:2::1",
            "2001:20::1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "3fff::1",
        ];
        for ip in yes {
            assert!(on_internet(ip.parse().unwrap()), "{ip} should be in");
        }
        for ip in no {
            assert!(!on_internet(ip.parse().unwrap()), "{ip} should be out");
        }
    }
}
