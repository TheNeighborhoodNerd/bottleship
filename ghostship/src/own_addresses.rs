//! The machine's own addresses (#81), read from the kernel's files: IPv4
//! from `/proc/net/fib_trie` (the "host LOCAL" entries) and IPv6 from
//! `/proc/net/if_inet6`. Loopback is left out. With the container on its
//! own network these are only the container's, so Ghostship sends them only
//! when the host allows `suricata`, where they say which alerts are aimed at
//! this machine.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;

use ghostship_proto::MAX_OWN_ADDRESSES;

/// The largest file read (a busy router's trie is bigger; a host's isn't).
const MOST_BYTES: u64 = 1024 * 1024;

/// The IPv4 addresses `fib_trie` marks as this host's own.
pub fn parse_fib_trie(text: &str) -> BTreeSet<IpAddr> {
    let mut found = BTreeSet::new();
    let mut last: Option<Ipv4Addr> = None;
    for line in text.lines() {
        let line = line.trim_start_matches([' ', '|', '+', '-']);
        if let Ok(address) = line.trim().parse::<Ipv4Addr>() {
            last = Some(address);
        } else if line.trim() == "/32 host LOCAL"
            && let Some(address) = last
            && !address.is_loopback()
            && !address.is_unspecified()
        {
            found.insert(IpAddr::V4(address));
        }
    }
    found
}

/// The IPv6 addresses in `if_inet6` (32 hex digits first on each line).
pub fn parse_if_inet6(text: &str) -> BTreeSet<IpAddr> {
    text.lines()
        .filter_map(|line| {
            let hex = line.split_whitespace().next()?;
            let bits = u128::from_str_radix(hex, 16)
                .ok()
                .filter(|_| hex.len() == 32)?;
            let address = Ipv6Addr::from(bits);
            (!address.is_loopback() && !address.is_unspecified()).then_some(IpAddr::V6(address))
        })
        .collect()
}

fn read_small(path: &Path) -> String {
    use std::io::Read;
    let mut text = String::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(MOST_BYTES).read_to_string(&mut text);
    }
    text
}

/// This machine's own addresses, as text, at most [`MAX_OWN_ADDRESSES`].
pub fn read(proc_dir: &Path) -> Vec<String> {
    let mut found = parse_fib_trie(&read_small(&proc_dir.join("net/fib_trie")));
    found.extend(parse_if_inet6(&read_small(&proc_dir.join("net/if_inet6"))));
    found
        .into_iter()
        .take(MAX_OWN_ADDRESSES)
        .map(|address| address.to_string())
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_the_hosts_own_addresses_are_read() {
        let trie = "Main:
  +-- 0.0.0.0/0 3 0 5
     |-- 0.0.0.0
        /0 universe UNICAST
     +-- 192.168.104.0/24 2 0 2
        |-- 192.168.104.0
           /24 link UNICAST
        |-- 192.168.104.141
           /32 host LOCAL
        |-- 192.168.104.255
           /32 link BROADCAST
     +-- 127.0.0.0/8 2 0 2
        |-- 127.0.0.1
           /32 host LOCAL
Local:
  +-- 0.0.0.0/0 3 0 5
        |-- 192.168.104.141
           /32 host LOCAL
";
        let v4: Vec<String> = parse_fib_trie(trie)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(v4, vec!["192.168.104.141"]);
        let inet6 = "00000000000000000000000000000001 01 80 10 80       lo
fe80000000000000021132fffe2a4c5d 02 40 20 80     eth0
fd00000000000000000000000000abcd 02 40 00 80     eth0
";
        let v6: Vec<String> = parse_if_inet6(inet6)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(v6, vec!["fd00::abcd", "fe80::211:32ff:fe2a:4c5d"]);
    }
}
