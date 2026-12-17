//! Where a request comes from (f03, and the groundwork for f71).
//!
//! Two jobs:
//!
//! 1. [`client_address`]: the one function that says which address a visitor
//!    is at. Organizr trusted whatever a `X-Forwarded-For` header claimed, so
//!    anyone could pretend to be at home. Bottleship uses the real connection's
//!    address, and believes forwarding headers only from proxies it has been
//!    told to trust.
//! 2. [`home_network_check`]: while Bottleship is in home-network mode, refuse
//!    anything that looks like it arrived from the internet.
//!
//! The home-network check is a seatbelt chime, not a lock. It stops Bottleship
//!    being put online by accident (a forwarded router port, a proxy pointed
//!    at it by hand). Someone determined can configure a proxy to get past
//!    it; the point is that it can't happen without them knowing.
//!
//! Headers a visitor can set are only ever used here to **refuse**. Nothing a
//! visitor sends can make them look more trusted.

use std::fmt;
use std::net::IpAddr;

use axum::http::HeaderMap;
use axum::http::header::{FORWARDED, HOST, VIA};

/// A range of addresses, such as `192.168.1.0/24` (the `ipnet` crate, #331).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Network(ipnet::IpNet);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotANetwork(pub String);

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Display for NotANetwork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "\"{}\" is not an address range. Use a form like 192.168.1.0/24 or fd00::/8.",
            self.0
        )
    }
}

impl Network {
    /// Reads `address/prefix`, or a single address.
    pub fn parse(text: &str) -> Result<Self, NotANetwork> {
        let text = text.trim();
        let read = if text.contains('/') {
            text.parse::<ipnet::IpNet>().ok()
        } else {
            text.parse::<IpAddr>().ok().map(ipnet::IpNet::from)
        };
        read.map(Self).ok_or_else(|| NotANetwork(text.to_string()))
    }

    pub fn contains(&self, address: IpAddr) -> bool {
        self.0.contains(&address.to_canonical())
    }
}

/// True for addresses that can only be on a home network, this machine, or a
/// private VPN: never a visitor arriving straight from the internet.
///
/// `extra` holds ranges the owner added with `BOTTLESHIP_HOME_NETWORKS` (needed
/// when a home network hands out public IPv6 addresses).
pub fn is_home_address(address: IpAddr, extra: &[Network]) -> bool {
    let built_in = match address.to_canonical() {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                // 100.64.0.0/10: shared addresses, used by Tailscale and
                // similar VPNs. Not reachable from the open internet.
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64)
        }
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    };
    built_in || extra.iter().any(|network| network.contains(address))
}

/// The header Caddy uses to prove a request came through Bottleship's own Caddy
/// snippet. Its value is a random key that only Bottleship and that snippet know.
pub const PROXY_KEY_HEADER: &str = "x-bottleship-proxy-key";
/// The visitor's address as Caddy worked it out (Caddy's `{client_ip}`,
/// which follows Caddy's own `trusted_proxies` setting, e.g. for Cloudflare).
pub const CLIENT_IP_HEADER: &str = "x-bottleship-client-ip";
/// `http` or `https`: how the visitor reached Caddy.
pub const SCHEME_HEADER: &str = "x-bottleship-scheme";

/// How the visitor's browser reached Bottleship (or Caddy, in front of it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Http,
    Https,
}

impl Scheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
        }
    }
}

/// Where a request really came from, worked out once per request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrival {
    /// The visitor's real address.
    pub visitor: IpAddr,
    /// How the visitor reached Bottleship.
    pub scheme: Scheme,
    /// The request came through the owner's proxy, carrying Bottleship's key:
    /// Caddy with Bottleship's snippet, or nginx / Traefik with Bottleship's
    /// copy-ready settings (step 12, f21).
    pub via_caddy: bool,
    /// Which proxy, as its Bottleship settings say. `Direct` when not through one.
    pub proxy: Proxy,
    /// Whether a home address reported by the proxy may be believed. Always
    /// true for a direct visit (checked on its own, see
    /// [`home_network_check`]). Through a proxy it starts false and is set
    /// only once the outside check passed for that proxy (see
    /// [`crate::caddy::HomeTrust`]): some set-ups make every visitor look
    /// local (rootless Podman's port forwarding, routers that rewrite
    /// forwarded traffic), and "home network only" must not open to the
    /// internet then.
    pub home_trusted: bool,
}

impl Arrival {
    /// Whether this visitor counts as on the home network (or its VPN):
    /// "home network only" apps, dashboards and admin pages.
    pub fn at_home(&self, extra: &[Network]) -> bool {
        self.home_trusted && is_home_address(self.visitor, extra)
    }
}

/// The header Bottleship's settings for each proxy set, naming the proxy. Only
/// believed alongside the key, which the same settings set.
pub const PROXY_HEADER: &str = "x-bottleship-proxy";

/// Which proxy passed a request on. They report the visitor differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proxy {
    Direct,
    /// Caddy: `X-Bottleship-Client-Ip` and `X-Bottleship-Scheme`, from Bottleship's snippet.
    Caddy,
    /// nginx and Nginx Proxy Manager: the same two headers, from Bottleship's
    /// settings (`$remote_addr`, `$scheme`).
    Nginx,
    /// Traefik can't put the visitor's address in a header of Bottleship's
    /// choosing, and passes a visitor's own `X-Bottleship-Client-Ip` through
    /// untouched (seen 2026-11-13, Traefik 3.3). It does replace
    /// `X-Real-Ip` and `X-Forwarded-Proto` with its own, so those are read.
    Traefik,
}

impl Proxy {
    /// How it is stored and named in settings.
    pub fn key(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Caddy => "caddy",
            Self::Nginx => "nginx",
            Self::Traefik => "traefik",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [Self::Direct, Self::Caddy, Self::Nginx, Self::Traefik]
            .into_iter()
            .find(|proxy| proxy.key() == key)
    }
}

/// A request carried Bottleship's Caddy key but not the rest of what the snippet
/// always sends. Refused: guessing would make every visitor look like Caddy,
/// which is on the home network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrokenProxyHeaders;

/// Works out where a request came from.
///
/// Organizr trusted whatever `X-Forwarded-For` claimed, so anyone could
/// pretend to be at home. Bottleship believes forwarded details only when **both**
/// hold:
///
/// - the request carries Bottleship's random Caddy key (`proxy_key`), which only
///   Bottleship's snippet in Caddy knows, and
/// - the connection itself comes from the home network or this machine
///   (where Caddy is), never straight from the internet.
///
/// Anything else is answered from the real connection: its address, plain
/// HTTP. `X-Forwarded-For` and friends are never read.
pub fn arrival(
    peer: IpAddr,
    headers: &HeaderMap,
    proxy_key: Option<&str>,
    extra_home_networks: &[Network],
) -> Result<Arrival, BrokenProxyHeaders> {
    let peer = peer.to_canonical();
    let direct = Arrival {
        visitor: peer,
        scheme: Scheme::Http,
        via_caddy: false,
        proxy: Proxy::Direct,
        home_trusted: true,
    };
    let Some(expected) = proxy_key.filter(|key| !key.is_empty()) else {
        return Ok(direct);
    };
    let Some(sent) = only_one(headers, PROXY_KEY_HEADER) else {
        return Ok(direct);
    };
    let matches: bool = subtle::ConstantTimeEq::ct_eq(sent.as_bytes(), expected.as_bytes()).into();
    if !matches || !is_home_address(peer, extra_home_networks) {
        return Ok(direct);
    }
    // Missing means Caddy: Bottleship's first snippets didn't name it.
    let proxy = match only_one(headers, PROXY_HEADER).map(str::trim) {
        None | Some("caddy") => Proxy::Caddy,
        Some("nginx") => Proxy::Nginx,
        Some("traefik") => Proxy::Traefik,
        Some(_) => return Err(BrokenProxyHeaders),
    };
    let (address_header, scheme_header) = match proxy {
        Proxy::Traefik => ("x-real-ip", "x-forwarded-proto"),
        _ => (CLIENT_IP_HEADER, SCHEME_HEADER),
    };
    let visitor = only_one(headers, address_header)
        .and_then(|text| text.trim().parse::<IpAddr>().ok())
        .ok_or(BrokenProxyHeaders)?;
    let scheme = match only_one(headers, scheme_header).map(str::trim) {
        Some("https") => Scheme::Https,
        Some("http") => Scheme::Http,
        _ => return Err(BrokenProxyHeaders),
    };
    Ok(Arrival {
        visitor: visitor.to_canonical(),
        scheme,
        via_caddy: true,
        proxy,
        // Until the outside check says otherwise (`web::arrival_check`).
        home_trusted: false,
    })
}

/// Whether the request carries `key` in Bottleship's key header (sent once),
/// wherever it came from. Used only to tell a leaked key apart from a plain
/// stray request: never to trust anything.
pub fn carries_key(headers: &HeaderMap, key: Option<&str>) -> bool {
    let Some(expected) = key.filter(|key| !key.is_empty()) else {
        return false;
    };
    only_one(headers, PROXY_KEY_HEADER).is_some_and(|sent| {
        subtle::ConstantTimeEq::ct_eq(sent.as_bytes(), expected.as_bytes()).into()
    })
}

/// Headers Caddy never adds itself but passes on from whoever sent them. On
/// a request through Caddy, any of them means another proxy stood before
/// Caddy (a Cloudflare tunnel, nginx on another machine).
const BEFORE_CADDY_HEADERS: [&str; 4] = [
    "forwarded",
    "cf-connecting-ip",
    "true-client-ip",
    "x-real-ip",
];

/// True if a request that came through Caddy went through another proxy
/// first (step 28, f105). Caddy sets `X-Forwarded-For` to the one address
/// it saw, unless told to trust a proxy in front, which then makes a list.
/// A visit like that never counts as home: the address Caddy reports may
/// be the other proxy's.
pub fn proxy_before_caddy(headers: &HeaderMap) -> bool {
    if BEFORE_CADDY_HEADERS
        .iter()
        .any(|name| headers.contains_key(*name))
    {
        return true;
    }
    // Caddy (2.11 and later) adds its own `Via: 2.0 Caddy`; a proxy before it
    // adds an entry of its own first (`1.1 nginx, 2.0 Caddy`).
    let mut via = headers.get_all(VIA).iter();
    match (via.next(), via.next()) {
        (None, _) => {}
        (Some(_), Some(_)) => return true,
        (Some(one), None) => {
            let caddy_alone = one.to_str().is_ok_and(|text| {
                !text.contains(',')
                    && text
                        .split_whitespace()
                        .nth(1)
                        .is_some_and(|name| name.eq_ignore_ascii_case("caddy"))
            });
            if !caddy_alone {
                return true;
            }
        }
    }
    let mut forwarded = headers.get_all("x-forwarded-for").iter();
    match (forwarded.next(), forwarded.next()) {
        (None, _) => false,
        (Some(_), Some(_)) => true,
        (Some(one), None) => one.to_str().map_or(true, |text| text.contains(',')),
    }
}

/// The value of a header sent exactly once, as text. Two copies count as
/// none: one of them may be the visitor's own.
pub(crate) fn only_one<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let first = values.next()?;
    if values.next().is_some() {
        return None;
    }
    first.to_str().ok()
}

/// Why a request was refused in home-network mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeRefusal {
    /// The connection comes from an address outside the home network.
    OutsideAddress,
    /// The request passed through a proxy on its way here.
    CameThroughProxy,
    /// The request was addressed to a public-looking name (like
    /// `bottleship.example.com`) instead of an IP address or a local name.
    PublicName,
}

impl HomeRefusal {
    /// What the visitor is told. Says what to do next.
    pub fn message(self) -> &'static str {
        match self {
            Self::OutsideAddress => {
                "Bottleship is in home-network mode and only answers devices on the home network or VPN. To use it from outside, the admin must set up two-factor and connect a domain from inside Bottleship."
            }
            Self::CameThroughProxy => {
                "Bottleship is in home-network mode and this request came through a proxy. To put Bottleship behind a proxy, the admin must set up two-factor and use Bottleship's own Connect screen."
            }
            Self::PublicName => {
                "Bottleship is in home-network mode and only answers to its IP address or a local name (like http://your-server:8585). To use a domain, the admin must set up two-factor and add the domain from inside Bottleship."
            }
        }
    }
}

/// Why a request was refused because of how it reached Bottleship through Caddy,
/// or didn't.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaddyRefusal {
    /// Caddy passed it on, but Bottleship is still in home-network mode.
    NotOnlineYet,
    /// Bottleship is online, and this came straight to Bottleship instead of through
    /// Caddy.
    NotThroughCaddy,
    /// Bottleship is online, and this came over plain http.
    NotHttps,
    /// Bottleship is online, and this asked for a name Bottleship doesn't answer to.
    WrongName,
    /// It carried Bottleship's key without the rest of what Caddy sends.
    BrokenProxyHeaders,
}

impl CaddyRefusal {
    /// What the visitor is told. Says what to do next.
    pub fn message(self) -> &'static str {
        match self {
            Self::NotOnlineYet => {
                "Bottleship is connected to Caddy but is not online yet. The admin can put it online from Bottleship's Proxy page, on the home network."
            }
            Self::NotThroughCaddy => {
                "Bottleship is online, so it only answers at its web address (https://...), through Caddy. If Caddy is broken, run this on the server to go back to home-network mode: bottleship offline"
            }
            Self::NotHttps => {
                "Bottleship is online and only answers over https. Open the address starting with https:// instead."
            }
            Self::WrongName => {
                "Bottleship does not answer to this name. Open it at its own web address."
            }
            Self::BrokenProxyHeaders => {
                "Bottleship could not tell where this request came from, so it was refused. The admin can fix this by sending Bottleship's settings to Caddy again."
            }
        }
    }
}

/// Headers that proxies add. Seeing any of them means a proxy is in front.
const PROXY_HEADERS: [&str; 6] = [
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "x-real-ip",
    "cf-connecting-ip",
    "true-client-ip",
];

/// Name endings that only exist on private networks. `.localhost` names
/// always mean "this computer" (browsers never look them up elsewhere), which
/// makes them handy for trying out a hosted website on the server itself.
const LOCAL_ENDINGS: [&str; 7] = [
    ".lan",
    ".local",
    ".home",
    ".home.arpa",
    ".internal",
    ".localdomain",
    ".localhost",
];

/// The three checks made on every request while Bottleship is in home-network mode.
pub fn home_network_check(
    peer: IpAddr,
    headers: &HeaderMap,
    extra_home_networks: &[Network],
) -> Result<(), HomeRefusal> {
    if !is_home_address(peer, extra_home_networks) {
        return Err(HomeRefusal::OutsideAddress);
    }
    if headers.contains_key(FORWARDED)
        || headers.contains_key(VIA)
        || PROXY_HEADERS.iter().any(|name| headers.contains_key(*name))
    {
        return Err(HomeRefusal::CameThroughProxy);
    }
    for host in headers.get_all(HOST) {
        let local = host
            .to_str()
            .is_ok_and(|host| is_local_name(host, extra_home_networks));
        if !local {
            return Err(HomeRefusal::PublicName);
        }
    }
    Ok(())
}

/// True if a `Host` header names this server the way a home network would:
/// by a home IP address, or by a name with no public ending.
pub fn is_local_name(host: &str, extra_home_networks: &[Network]) -> bool {
    let host = host.trim();
    // Drop the port, taking care with IPv6 addresses like `[fd00::1]:8585`.
    let name = if let Some(rest) = host.strip_prefix('[') {
        match rest.split_once(']') {
            Some((address, _)) => address,
            None => return false,
        }
    } else {
        match host.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => name,
            _ => host,
        }
    };

    if let Ok(address) = name.parse::<IpAddr>() {
        return is_home_address(address, extra_home_networks);
    }
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    if name.is_empty() {
        return false;
    }
    !name.contains('.') || LOCAL_ENDINGS.iter().any(|ending| name.ends_with(ending))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use axum::http::HeaderValue;

    use super::*;

    fn headers_of(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(
                axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                value.parse().unwrap(),
            );
        }
        headers
    }

    #[test]
    fn caddy_alone_is_not_a_proxy_before_caddy() {
        // What Caddy itself sends Bottleship: one forwarded address.
        // Exactly what Caddy 2.11.9 sent Bottleship on dev-box (2026-11-18).
        let alone = headers_of(&[
            ("via", "2.0 Caddy"),
            ("x-forwarded-for", "203.0.113.9"),
            ("x-forwarded-proto", "https"),
            ("x-forwarded-host", "example.com"),
        ]);
        assert!(!proxy_before_caddy(&alone));
        assert!(!proxy_before_caddy(&HeaderMap::new()));
    }

    #[test]
    fn another_proxys_headers_mean_one_stood_before_caddy() {
        for pair in [
            ("cf-connecting-ip", "198.51.100.7"),
            ("true-client-ip", "198.51.100.7"),
            ("x-real-ip", "198.51.100.7"),
            ("via", "1.1 tunnel"),
            ("via", "1.1 nginx, 2.0 Caddy"),
            ("via", "2.0 Caddy, 2.0 Caddy"),
            ("forwarded", "for=198.51.100.7"),
            ("x-forwarded-for", "198.51.100.7, 192.168.1.30"),
        ] {
            assert!(proxy_before_caddy(&headers_of(&[pair])), "{pair:?}");
        }
        let twice = headers_of(&[
            ("x-forwarded-for", "198.51.100.7"),
            ("x-forwarded-for", "192.168.1.30"),
        ]);
        assert!(proxy_before_caddy(&twice));
    }

    #[test]
    fn carrying_the_key_needs_exactly_the_key_once() {
        let key = "abc123";
        assert!(carries_key(
            &headers_of(&[(PROXY_KEY_HEADER, key)]),
            Some(key)
        ));
        assert!(!carries_key(
            &headers_of(&[(PROXY_KEY_HEADER, "abc124")]),
            Some(key)
        ));
        assert!(!carries_key(
            &headers_of(&[(PROXY_KEY_HEADER, key), (PROXY_KEY_HEADER, key)]),
            Some(key)
        ));
        assert!(!carries_key(
            &headers_of(&[(PROXY_KEY_HEADER, "")]),
            Some("")
        ));
        assert!(!carries_key(&headers_of(&[(PROXY_KEY_HEADER, key)]), None));
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(*name, HeaderValue::from_static(value));
        }
        map
    }

    #[test]
    fn address_ranges_are_read_and_matched() {
        let lan = Network::parse("192.168.1.0/24").unwrap();
        assert!(lan.contains(ip("192.168.1.77")));
        assert!(!lan.contains(ip("192.168.2.77")));
        // An IPv4 address written the IPv6 way is the same address.
        assert!(lan.contains(ip("::ffff:192.168.1.77")));

        let single = Network::parse("192.168.104.5").unwrap();
        assert!(single.contains(ip("192.168.104.5")));
        assert!(!single.contains(ip("192.168.104.6")));

        let everything = Network::parse("0.0.0.0/0").unwrap();
        assert!(everything.contains(ip("8.8.8.8")));
        assert!(!everything.contains(ip("2001:db8::1")));

        let v6 = Network::parse(" 2001:db8:1::/48 ").unwrap();
        assert!(v6.contains(ip("2001:db8:1:5::9")));
        assert!(!v6.contains(ip("2001:db8:2::9")));

        for bad in [
            "",
            "home",
            "192.168.1.0/33",
            "fd00::/129",
            "192.168.104.0/x",
        ] {
            assert!(Network::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn home_addresses_are_private_ranges_this_machine_and_vpns() {
        for home in [
            "127.0.0.1",
            "192.168.114.3",
            "172.16.0.9",
            "172.31.255.1",
            "192.168.0.10",
            "169.254.3.4",
            "100.64.0.1",
            "100.127.255.254",
            "::1",
            "fd12:3456::1",
            "fe80::1",
            "::ffff:192.168.1.5",
        ] {
            assert!(is_home_address(ip(home), &[]), "{home}");
        }
        for outside in [
            "8.8.8.8",
            "172.32.0.1",
            "100.63.255.255",
            "100.128.0.1",
            "2001:db8::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!is_home_address(ip(outside), &[]), "{outside}");
        }
    }

    #[test]
    fn the_owner_can_add_their_own_home_ranges() {
        let extra = [Network::parse("2001:db8:aaaa::/48").unwrap()];
        assert!(is_home_address(ip("2001:db8:aaaa::7"), &extra));
        assert!(!is_home_address(ip("2001:db8:bbbb::7"), &extra));
    }

    const KEY: &str = "k3y-only-caddy-knows";

    fn from_caddy(extra: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = headers(&[
            ("x-bottleship-proxy-key", KEY),
            ("x-bottleship-client-ip", "203.0.113.9"),
            ("x-bottleship-scheme", "https"),
        ]);
        for (name, value) in extra {
            map.insert(*name, HeaderValue::from_static(value));
        }
        map
    }

    #[test]
    fn without_caddy_the_connection_is_the_answer() {
        // The visitor claims to be at home. Nobody asked them.
        let forged = headers(&[
            ("x-forwarded-for", "192.168.1.5"),
            ("x-bottleship-client-ip", "192.168.1.5"),
            ("x-bottleship-scheme", "https"),
        ]);
        let got = arrival(ip("203.0.113.9"), &forged, Some(KEY), &[]);
        assert_eq!(
            got,
            Ok(Arrival {
                visitor: ip("203.0.113.9"),
                scheme: Scheme::Http,
                via_caddy: false,
                proxy: Proxy::Direct,
                home_trusted: true,
            })
        );
    }

    #[test]
    fn caddy_with_the_key_on_the_home_network_is_believed() {
        let got = arrival(ip("172.18.0.3"), &from_caddy(&[]), Some(KEY), &[]);
        assert_eq!(
            got,
            Ok(Arrival {
                visitor: ip("203.0.113.9"),
                scheme: Scheme::Https,
                via_caddy: true,
                proxy: Proxy::Caddy,
                home_trusted: false,
            })
        );
        // An IPv4 visitor written the IPv6 way is the same visitor.
        let mapped = from_caddy(&[("x-bottleship-client-ip", "::ffff:203.0.113.9")]);
        assert_eq!(
            arrival(ip("127.0.0.1"), &mapped, Some(KEY), &[]).map(|a| a.visitor),
            Ok(ip("203.0.113.9"))
        );
    }

    #[test]
    fn the_key_from_the_internet_is_not_enough() {
        // Someone who learned the key still can't use it from outside: the
        // connection must come from where Caddy is.
        let got = arrival(ip("198.51.100.4"), &from_caddy(&[]), Some(KEY), &[]);
        assert_eq!(
            got.map(|a| (a.visitor, a.via_caddy)),
            Ok((ip("198.51.100.4"), false))
        );
    }

    #[test]
    fn a_wrong_or_doubled_key_is_ignored() {
        let wrong = from_caddy(&[("x-bottleship-proxy-key", "guess")]);
        assert_eq!(
            arrival(ip("127.0.0.1"), &wrong, Some(KEY), &[]).map(|a| a.via_caddy),
            Ok(false)
        );
        let mut doubled = from_caddy(&[]);
        doubled.append("x-bottleship-proxy-key", HeaderValue::from_static(KEY));
        assert_eq!(
            arrival(ip("127.0.0.1"), &doubled, Some(KEY), &[]).map(|a| a.via_caddy),
            Ok(false)
        );
        // No key set up yet: nothing is believed, whatever is sent.
        assert_eq!(
            arrival(ip("127.0.0.1"), &from_caddy(&[]), None, &[]).map(|a| a.via_caddy),
            Ok(false)
        );
        assert_eq!(
            arrival(
                ip("127.0.0.1"),
                &headers(&[("x-bottleship-proxy-key", "")]),
                Some(""),
                &[]
            )
            .map(|a| a.via_caddy),
            Ok(false)
        );
    }

    #[test]
    fn traefik_is_read_from_the_headers_it_controls() {
        // Traefik passes a visitor's own X-Bottleship-Client-Ip through, but
        // replaces X-Real-Ip and X-Forwarded-Proto.
        let mut traefik = from_caddy(&[("x-bottleship-proxy", "traefik")]);
        traefik.insert(
            "x-bottleship-client-ip",
            HeaderValue::from_static("192.168.1.5"),
        );
        traefik.insert("x-real-ip", HeaderValue::from_static("198.51.100.7"));
        traefik.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        let got = arrival(ip("172.18.0.4"), &traefik, Some(KEY), &[]).unwrap();
        assert_eq!(
            (got.visitor, got.proxy),
            (ip("198.51.100.7"), Proxy::Traefik)
        );
        // nginx sets Bottleship's own headers, like Caddy.
        let nginx = from_caddy(&[("x-bottleship-proxy", "nginx")]);
        let got = arrival(ip("172.18.0.4"), &nginx, Some(KEY), &[]).unwrap();
        assert_eq!((got.visitor, got.proxy), (ip("203.0.113.9"), Proxy::Nginx));
        // A proxy Bottleship doesn't know: refused, never guessed.
        let odd = from_caddy(&[("x-bottleship-proxy", "haproxy")]);
        assert_eq!(
            arrival(ip("172.18.0.4"), &odd, Some(KEY), &[]),
            Err(BrokenProxyHeaders)
        );
    }

    #[test]
    fn the_key_without_a_readable_visitor_is_refused() {
        for (name, value) in [
            ("x-bottleship-client-ip", "not-an-address"),
            ("x-bottleship-client-ip", "192.168.1.5, 203.0.113.9"),
            ("x-bottleship-scheme", "ftp"),
        ] {
            let broken = from_caddy(&[(name, value)]);
            assert_eq!(
                arrival(ip("127.0.0.1"), &broken, Some(KEY), &[]),
                Err(BrokenProxyHeaders),
                "{name}: {value}"
            );
        }
        let mut missing = from_caddy(&[]);
        missing.remove("x-bottleship-client-ip");
        assert_eq!(
            arrival(ip("127.0.0.1"), &missing, Some(KEY), &[]),
            Err(BrokenProxyHeaders)
        );
    }

    #[test]
    fn home_mode_accepts_a_plain_request_from_the_home_network() {
        for host in [
            "192.168.1.5:8585",
            "192.168.1.5",
            "your-server:8585",
            "nas.lan",
            "bottleship.local:8585",
            "box.home.arpa",
            "localhost:8585",
            "[fd00::5]:8585",
            "NAS.LAN.",
            "blog.localhost:8585",
        ] {
            let request = headers(&[("host", host)]);
            assert_eq!(
                home_network_check(ip("192.168.1.20"), &request, &[]),
                Ok(()),
                "{host}"
            );
        }
        // Old clients that send no Host header at all are fine too.
        assert_eq!(
            home_network_check(ip("192.168.1.20"), &headers(&[]), &[]),
            Ok(())
        );
    }

    #[test]
    fn home_mode_refuses_a_visitor_from_outside() {
        // A forwarded router port: the visitor's own address shows up.
        let request = headers(&[("host", "203.0.113.50:8585")]);
        assert_eq!(
            home_network_check(ip("198.51.100.4"), &request, &[]),
            Err(HomeRefusal::OutsideAddress)
        );
    }

    #[test]
    fn home_mode_refuses_requests_that_came_through_a_proxy() {
        for header in [
            "forwarded",
            "via",
            "x-forwarded-for",
            "x-forwarded-host",
            "x-forwarded-proto",
            "x-real-ip",
            "cf-connecting-ip",
            "true-client-ip",
        ] {
            let request = headers(&[("host", "192.168.1.5:8585"), (header, "anything")]);
            assert_eq!(
                home_network_check(ip("192.168.1.2"), &request, &[]),
                Err(HomeRefusal::CameThroughProxy),
                "{header}"
            );
        }
    }

    #[test]
    fn a_forged_im_at_home_header_never_helps() {
        // From outside, claiming a home address: still refused, and for
        // being outside, since the real connection address is checked first.
        let request = headers(&[
            ("host", "192.168.1.5:8585"),
            ("x-forwarded-for", "192.168.1.20"),
            ("x-real-ip", "127.0.0.1"),
        ]);
        assert_eq!(
            home_network_check(ip("198.51.100.4"), &request, &[]),
            Err(HomeRefusal::OutsideAddress)
        );
    }

    #[test]
    fn home_mode_refuses_public_looking_names() {
        for host in [
            "bottleship.example.com",
            "example.com:8585",
            "8.8.8.8:8585",
            "[2001:db8::1]:8585",
            "",
            "[fd00::5",
        ] {
            let request = headers(&[("host", host)]);
            assert_eq!(
                home_network_check(ip("192.168.1.2"), &request, &[]),
                Err(HomeRefusal::PublicName),
                "{host:?}"
            );
        }
    }

    #[test]
    fn two_host_headers_must_both_be_local() {
        let request = headers(&[("host", "nas.lan"), ("host", "bottleship.example.com")]);
        assert_eq!(
            home_network_check(ip("192.168.1.2"), &request, &[]),
            Err(HomeRefusal::PublicName)
        );
    }

    #[test]
    fn every_refusal_tells_the_visitor_what_to_do() {
        for refusal in [
            HomeRefusal::OutsideAddress,
            HomeRefusal::CameThroughProxy,
            HomeRefusal::PublicName,
        ] {
            assert!(refusal.message().contains("two-factor"));
        }
    }
}
