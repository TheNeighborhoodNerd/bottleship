//! Which checks point at a host, or at one of its containers (Status, 0.0.5).
//!
//! A host's page links to `/admin/monitor?host=<machine id>` for "this
//! host's checks", and a container's page adds
//! `&container=<name>`. A check is on a host when the host in its address is
//! one of the host's own names or addresses (its hostname, the address it is
//! reached at, the addresses Ghostship reports), or the name of one of its
//! containers (an address like `http://jellyfin:8096` inside a container
//! network). It is on a container when the host is the container's name, or
//! when the host is the machine's and the port is one the container
//! publishes.
//!
//! Checks of `localhost` are not matched to any host: Bottleship can't tell
//! from the address which machine it runs on.

use ghostship_proto::Container;
use url::Url;

/// The host (lower case, IPv6 without brackets) and port an address names.
/// The port is the scheme's usual one when none is written (443 for https).
/// An address without a scheme (`host:port`, as TCP checks are written) is
/// read as one.
pub fn host_and_port(address: &str) -> Option<(String, Option<u16>)> {
    let address = address.trim();
    let parsed = if address.contains("://") {
        Url::parse(address).ok()?
    } else {
        Url::parse(&["tcp://", address].concat()).ok()?
    };
    let host = match parsed.host()? {
        url::Host::Domain(name) => name.trim_end_matches('.').to_ascii_lowercase(),
        url::Host::Ipv4(ip) => ip.to_string(),
        url::Host::Ipv6(ip) => ip.to_string(),
    };
    (!host.is_empty()).then_some((host, parsed.port_or_known_default()))
}

/// The name in one of a host's own addresses: a bare IP as it is (an IPv6
/// one has no brackets, so it is no address `host_and_port` can read), or
/// the host of an address.
fn own_name(line: &str) -> Option<String> {
    let line = line.trim();
    let bare = line.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<std::net::IpAddr>() {
        Ok(ip) => Some(ip.to_string()),
        Err(_) => host_and_port(line).map(|(host, _)| host),
    }
}

/// The ports on the host one of a container's port lines publishes, as a
/// first and last port: `0.0.0.0:8096->8096/tcp` gives 8096 to 8096,
/// `0.0.0.0:8000-8010->8000-8010/tcp` gives 8000 to 8010, and a bare `8123`
/// (a container on the host's own network) gives 8123.
pub fn published(line: &str) -> Option<(u16, u16)> {
    let outside = line.split_once("->").map_or(line, |(outside, _)| outside);
    let outside = outside.split('/').next()?;
    let ports = outside.rsplit_once(':').map_or(outside, |(_, ports)| ports);
    match ports.split_once('-') {
        Some((first, last)) => Some((first.parse().ok()?, last.parse().ok()?)),
        None => {
            let port = ports.parse().ok()?;
            Some((port, port))
        }
    }
}

/// One host, as checks are matched against it.
pub struct HostNames<'a> {
    /// Its names and addresses, lower case.
    pub names: Vec<String>,
    /// Its containers, from the latest list.
    pub containers: &'a [Container],
}

impl<'a> HostNames<'a> {
    /// The names and addresses of a host: its hostname, the address it is
    /// reached at and its own addresses (one per line, as kept).
    pub fn new(
        hostname: &str,
        reach: &str,
        own_addresses: &str,
        containers: &'a [Container],
    ) -> Self {
        let mut names: Vec<String> = Vec::new();
        let mut add = |name: String| {
            if !name.is_empty() && name != "localhost" && !names.contains(&name) {
                names.push(name);
            }
        };
        add(hostname.trim().trim_end_matches('.').to_ascii_lowercase());
        for line in std::iter::once(reach).chain(own_addresses.lines()) {
            if let Some(host) = own_name(line) {
                add(host);
            }
        }
        Self { names, containers }
    }

    /// Whether a check of `address` is on this host.
    pub fn has(&self, address: &str) -> bool {
        let Some((host, _)) = host_and_port(address) else {
            return false;
        };
        self.names.contains(&host)
            || self
                .containers
                .iter()
                .any(|container| container.name.eq_ignore_ascii_case(&host))
    }

    /// Whether a check of `address` is on the container named `name` on this
    /// host.
    pub fn has_in(&self, address: &str, name: &str) -> bool {
        let Some(container) = self
            .containers
            .iter()
            .find(|container| container.name == name)
        else {
            return false;
        };
        let Some((host, port)) = host_and_port(address) else {
            return false;
        };
        if container.name.eq_ignore_ascii_case(&host) {
            return true;
        }
        self.names.contains(&host)
            && port.is_some_and(|port| {
                container
                    .ports
                    .iter()
                    .filter_map(|line| published(line))
                    .any(|(first, last)| (first..=last).contains(&port))
            })
    }
}

/// A host's own addresses as kept (one per line), or nothing for a host
/// that isn't there.
pub fn own_addresses(db: &rusqlite::Connection, machine: &str) -> rusqlite::Result<String> {
    use rusqlite::OptionalExtension;
    Ok(db
        .query_row(
            "SELECT own_addresses FROM machines WHERE id = ?1",
            [machine],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container(name: &str, ports: &[&str]) -> Container {
        Container {
            oom_killed: false,
            pod: None,
            name: name.into(),
            image: String::new(),
            state: "running".into(),
            status: String::new(),
            health: None,
            ports: ports.iter().map(|port| (*port).to_string()).collect(),
            protected: false,
            labels: Vec::new(),
        }
    }

    #[test]
    fn addresses_give_their_host_and_port() {
        assert_eq!(
            host_and_port("https://Media.Example.org/web"),
            Some(("media.example.org".into(), Some(443)))
        );
        assert_eq!(
            host_and_port("http://10.0.0.5:8096/health"),
            Some(("10.0.0.5".into(), Some(8096)))
        );
        assert_eq!(
            host_and_port("10.0.0.5:5432"),
            Some(("10.0.0.5".into(), Some(5432)))
        );
        assert_eq!(
            host_and_port("http://[fd00::5]:80/"),
            Some(("fd00::5".into(), Some(80)))
        );
        assert_eq!(host_and_port(""), None);
    }

    #[test]
    fn port_lines_give_the_ports_on_the_host() {
        assert_eq!(published("0.0.0.0:8096->8096/tcp"), Some((8096, 8096)));
        assert_eq!(published("127.0.0.1:3300->3000"), Some((3300, 3300)));
        assert_eq!(published("[::]:53->53/udp"), Some((53, 53)));
        assert_eq!(
            published("0.0.0.0:8000-8010->8000-8010/tcp"),
            Some((8000, 8010))
        );
        assert_eq!(published("8123"), Some((8123, 8123)));
        assert_eq!(published("nonsense"), None);
    }

    #[test]
    fn checks_are_matched_to_a_host_and_its_containers() {
        let containers = [
            container("jellyfin", &["0.0.0.0:8096->8096/tcp"]),
            container("db", &[]),
        ];
        let host = HostNames::new("box", "10.0.0.5", "10.0.0.5\nfd00::5", &containers);
        assert!(host.has("http://10.0.0.5:8096"));
        assert!(host.has("https://box/"));
        assert!(host.has("http://jellyfin:8096"));
        assert!(host.has("http://[fd00::5]:9000"));
        assert!(!host.has("http://10.0.0.6:8096"));
        assert!(!host.has("http://localhost:8096"));

        assert!(host.has_in("http://10.0.0.5:8096/health", "jellyfin"));
        assert!(host.has_in("http://jellyfin:8096", "jellyfin"));
        assert!(!host.has_in("http://10.0.0.5:9000", "jellyfin"));
        assert!(!host.has_in("http://10.0.0.6:8096", "jellyfin"));
        assert!(!host.has_in("http://10.0.0.5:8096", "db"));
        assert!(!host.has_in("http://10.0.0.5:8096", "missing"));
    }
}
