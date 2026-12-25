//! A small HTTP/1.1 client for asking apps on the home network for their
//! news: what's playing on Jellyfin, Pi-hole's counts, upcoming releases
//! (app widgets, roadmap step 13).
//!
//! The HTTP itself is `hyper`'s (issue #9: the first professional review
//! said not to hand-roll it). This file only adds Bottleship's rules: plain
//! `http://` only (apps on the home network, reached by name or number and
//! port, as Caddy reaches them), one request per connection, no redirects
//! followed, a time limit and a size limit. Addresses come only from
//! admins, like the up/down check's; Bottleship asks on its own, from the
//! server, and visitors only ever see what Bottleship made of the answer.

use std::fmt;
use std::future::Future;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::header::{ACCEPT, CONNECTION, CONTENT_TYPE, HOST, HeaderName, HeaderValue, USER_AGENT};
use hyper::{Method, Uri};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;

/// The longest Bottleship waits for an app.
pub const WAIT: Duration = Duration::from_secs(10);
/// The most of an app's answer Bottleship reads. Widgets need a few fields.
pub const MAX_ANSWER_BYTES: usize = 1024 * 1024;

/// The TLS settings for the few places Bottleship asks an https address (plex.tv,
/// the check for a new Bottleship version), made once: the system's trusted
/// certificates, and the same `ring` crypto the mail connection uses.
pub fn https_config() -> Result<std::sync::Arc<rustls::ClientConfig>, String> {
    use std::sync::Arc;
    static CONFIG: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = rustls::RootCertStore::empty();
            let found = rustls_native_certs::load_native_certs();
            let (added, _) = roots.add_parsable_certificates(found.certs);
            if added == 0 {
                return Err("this computer has no trusted certificates".to_string());
            }
            let config = rustls::ClientConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .map_err(|error| error.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
            Ok(Arc::new(config))
        })
        .clone()
}

/// Where an app is: `http://host:port`, maybe with a path it lives under
/// (`http://nas:8080/sonarr`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppAddress {
    pub host: String,
    pub port: u16,
    /// `""`, or a path starting with `/` and not ending with one.
    pub base: String,
    /// The typed path ended with `/` (`https://site/feed/`). Kept only for
    /// reading the address itself (a feed): other reads join their own
    /// `/api/…` to `base` as before (review, 2026-11-20).
    pub slash: bool,
    /// `https://` (app connections, step 29). Only [`AppAddress::parse_connection`]
    /// reads one; everything else is plain `http://`.
    pub secure: bool,
}

impl AppAddress {
    /// Reads `http://jellyfin:8096`, `http://192.168.1.5:8989/sonarr/` or
    /// `http://[fd00::5]:8080`. Anything else (https, a name and password in
    /// the address, a query) is refused.
    pub fn parse(text: &str) -> Option<Self> {
        let rest = text.trim();
        let rest = rest
            .get(..7)
            .filter(|scheme| scheme.eq_ignore_ascii_case("http://"))
            .map(|_| &rest[7..])?;
        Self::parse_rest(rest, false)
    }

    /// Like [`AppAddress::parse`], also taking `https://` (port 443 unless
    /// given): an app connection's address (step 29).
    pub fn parse_connection(text: &str) -> Option<Self> {
        let text = text.trim();
        if text
            .get(..8)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
        {
            return Self::parse_rest(&text[8..], true);
        }
        Self::parse(text)
    }

    /// The first character that keeps this address from being read, when
    /// it is in its path (`?`, `#`, a `%` escape that isn't plain), to name
    /// it to the admin. `None` when the address is fine or wrong some other
    /// way.
    pub fn refused_character(text: &str) -> Option<char> {
        let text = text.trim();
        let lower = text.to_ascii_lowercase();
        let rest = if lower.starts_with("https://") {
            &text[8..]
        } else if lower.starts_with("http://") {
            &text[7..]
        } else {
            return None;
        };
        let path = &rest[rest.find(['/', '?', '#'])?..];
        path_problem(path).filter(|c| c.is_ascii_graphic())
    }

    fn parse_rest(rest: &str, secure: bool) -> Option<Self> {
        let (authority, path) = match rest.find(['/', '?', '#']) {
            Some(at) => rest.split_at(at),
            None => (rest, ""),
        };
        // A name and password (`user:pw@host`) or odd characters before
        // the path are refused; `@` inside the path (`/@user.rss`) is not.
        if authority.contains(['@', '\\']) || path_problem(path).is_some() {
            return None;
        }
        let (host, port) = name_and_port(authority, secure)?;
        let base = path.trim_end_matches('/');
        let base_ok = !base.split('/').any(|part| part == "..");
        base_ok.then(|| Self {
            host,
            port,
            base: base.to_string(),
            slash: !base.is_empty() && path.ends_with('/'),
            secure,
        })
    }

    /// The `Host` header: `name:port`, with brackets for an IPv6 address.
    fn host_header(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

impl fmt::Display for AppAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scheme = if self.secure { "https" } else { "http" };
        let slash = if self.slash { "/" } else { "" };
        write!(f, "{scheme}://{}{}{slash}", self.host_header(), self.base)
    }
}

/// The machine and the port of a web address, from what stands between `//`
/// and the path: `nas:8080`, `192.168.1.5`, `[fd00::5]:8080`. The `url` crate
/// reads it, by the rules browsers have; Bottleship refuses what it would have
/// to change first (`127.1`, `0x7f.0.0.1`) and never guesses: an IPv6 address
/// needs its brackets, as `fd00::5:8080` could mean two things. The machine
/// comes back in small letters, an IPv6 address without its brackets.
pub(crate) fn name_and_port(authority: &str, secure: bool) -> Option<(String, u16)> {
    let plain =
        |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b':' | b'[' | b']');
    // `nas:` has the start of a port and no port.
    if !authority.bytes().all(plain) || authority.ends_with(':') {
        return None;
    }
    let scheme = if secure { "https://" } else { "http://" };
    let read = url::Url::parse(&[scheme, authority].concat()).ok()?;
    let port = read.port_or_known_default().filter(|port| *port != 0)?;
    let host = match authority.strip_prefix('[') {
        Some(inside) => inside.split_once(']')?.0,
        None => authority
            .split_once(':')
            .map_or(authority, |(host, _)| host),
    }
    .to_ascii_lowercase();
    let unchanged = match read.host()? {
        url::Host::Domain(name) => name == host,
        url::Host::Ipv4(ip) => ip.to_string() == host,
        url::Host::Ipv6(ip) => host.parse() == Ok(ip),
    };
    unchanged.then_some((host, port))
}

/// The first character in an address's path that Bottleship doesn't read
/// (review, 2026-11-20). Letters, digits, `/ - _ . @ ~ +` are plain once
/// the machine and port are read and the path starts with `/`. A `%`
/// escape is let through only for a character that can't change where the
/// path leads: never `%2F` (`/`), `%2E` (`.`), `%5C` (`\`), `%25` (`%`),
/// a `?`, `#` or a control character. A `?` query stays refused: other
/// reads add their own path and query to the address.
fn path_problem(path: &str) -> Option<char> {
    if !(path.is_empty() || path.starts_with('/')) {
        return path.chars().next();
    }
    let mut chars = path.chars();
    while let Some(c) = chars.next() {
        if c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | '@' | '~' | '+') {
            continue;
        }
        if c == '%' {
            let high = chars.next().and_then(|d| d.to_digit(16));
            let low = chars.next().and_then(|d| d.to_digit(16));
            let plain = match (high, low) {
                (Some(high), Some(low)) => u8::try_from(high * 16 + low).is_ok_and(|byte| {
                    !(byte < 0x20
                        || matches!(byte, 0x7f | b'/' | b'.' | b'\\' | b'%' | b'?' | b'#'))
                }),
                _ => false,
            };
            if plain {
                continue;
            }
        }
        return Some(c);
    }
    None
}

/// What Bottleship sends.
pub struct Request<'a> {
    pub method: &'a str,
    /// The path and query after the app's base: `/api/v3/calendar?start=…`.
    pub path: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    /// A JSON body, for the few apps that want one (Pi-hole's sign-in).
    pub json: Option<&'a str>,
    /// A form body (`application/x-www-form-urlencoded`), already encoded:
    /// qBittorrent's sign-in. Not sent with `json`.
    pub form: Option<&'a str>,
}

/// What came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub body: String,
    /// The answer's headers (names in lower case), visible text only, at
    /// most [`MAX_KEPT_HEADERS`].
    pub headers: Vec<(String, String)>,
}

/// How many of an answer's headers are kept.
pub const MAX_KEPT_HEADERS: usize = 64;
/// The longest header value kept (longer ones are left out).
pub const MAX_KEPT_HEADER_BYTES: usize = 4096;

impl Answer {
    /// The first header with this name (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(found, _)| found.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The `name=value` pairs the answer's `Set-Cookie` headers set, in
    /// order, without their attributes. Odd ones are left out: a name that
    /// isn't a plain token, or a value with spaces, `;`, quotes or `,`.
    pub fn cookies(&self) -> Vec<(String, String)> {
        let mut found: Vec<(String, String)> = self
            .headers
            .iter()
            .filter(|(name, _)| name == "set-cookie")
            .filter_map(|(_, value)| {
                let pair = value.split(';').next()?.trim();
                let (name, value) = pair.split_once('=')?;
                let name_ok = !name.is_empty()
                    && name.len() <= 64
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
                let value_ok = !value.is_empty()
                    && value.len() <= 1024
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_graphic() && !b";\",\\".contains(&b));
                (name_ok && value_ok).then(|| (name.to_string(), value.to_string()))
            })
            .collect();
        // One of each name: the last set wins, as in a browser.
        let mut kept: Vec<(String, String)> = Vec::new();
        for (name, value) in found.drain(..).rev() {
            if !kept.iter().any(|(seen, _)| *seen == name) {
                kept.push((name, value));
            }
        }
        kept.reverse();
        kept
    }
}

/// Keeps an answer's headers whose values are visible text.
fn kept_headers(headers: &hyper::HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            let value = value
                .to_str()
                .ok()
                .filter(|value| value.len() <= MAX_KEPT_HEADER_BYTES)?;
            Some((name.as_str().to_string(), value.to_string()))
        })
        .take(MAX_KEPT_HEADERS)
        .collect()
}

/// Why asking an app didn't work, in words an admin can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// Nothing answered (stopped, wrong address or port, a firewall).
    Unreachable(String),
    /// No answer in time.
    TimedOut,
    /// The answer wasn't HTTP, or was cut off, or was too big.
    BadAnswer,
    /// A header value with a line break or other control character: it could
    /// smuggle extra lines into the request, so nothing was sent.
    BadHeader,
    /// The address (after looking the name up) leads to a place Bottleship never
    /// reads from: see [`forbidden`].
    NotAllowed,
    /// An `https://` app showed a certificate other than the one the admin
    /// confirmed (step 29). Nothing was sent.
    CertificateChanged,
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(detail) => write!(f, "nothing answered ({detail})"),
            Self::TimedOut => write!(f, "no answer within {} seconds", WAIT.as_secs()),
            Self::BadAnswer => write!(f, "the answer couldn't be read"),
            Self::BadHeader => write!(f, "a key or setting holds characters that can't be sent"),
            Self::CertificateChanged => write!(
                f,
                "the app showed a different certificate from the one you confirmed, so nothing was sent"
            ),
            Self::NotAllowed => write!(
                f,
                "Bottleship does not read from this address (it leads to Bottleship's own back rooms or a link-local address)"
            ),
        }
    }
}

/// Caddy's usual admin port. Always protected, besides what
/// [`protect_ports`] adds.
const CADDY_ADMIN_PORT: u16 = 2019;

static PROTECTED_PORTS: OnceLock<Vec<u16>> = OnceLock::new();

static HOME_NETWORKS: OnceLock<Vec<crate::net::Network>> = OnceLock::new();

/// The admin's extra home networks (`BOTTLESHIP_HOME_NETWORKS`), which
/// [`download_public`] counts as home too. Set once at start.
pub fn know_home_networks(home: &[crate::net::Network]) {
    let _ = HOME_NETWORKS.set(home.to_vec());
}

/// The admin's extra home networks, as set at start (none before that).
pub fn home_networks() -> &'static [crate::net::Network] {
    HOME_NETWORKS.get().map_or(&[][..], Vec::as_slice)
}

/// Ports on this machine that widgets and checks may never reach (Bottleship's own
/// port and Caddy's admin port), besides Caddy's usual 2019. Set once at
/// start.
pub fn protect_ports(ports: &[u16]) {
    let _ = PROTECTED_PORTS.set(ports.to_vec());
}

static CADDY_ADMIN: OnceLock<(String, u16)> = OnceLock::new();

/// The addresses Caddy's admin name last looked up to, for when a lookup
/// fails.
static CADDY_ADMIN_SEEN: std::sync::Mutex<Vec<IpAddr>> = std::sync::Mutex::new(Vec::new());

/// Caddy's admin address when it is reached over the network (Caddy in a
/// sibling container, `http://caddy:2019`): its addresses are kept out of
/// on that port too, not just this machine's (#130). Set once at start.
pub fn protect_caddy_admin(host: &str, port: u16) {
    let _ = CADDY_ADMIN.set((host.to_string(), port));
}

/// Whether `ip` is one of this machine's own addresses (its container or
/// network address, not only loopback): one it can open a socket on (#130).
fn is_this_machine(ip: IpAddr) -> bool {
    std::net::UdpSocket::bind(SocketAddr::new(ip.to_canonical(), 0)).is_ok()
}

/// The ports Bottleship protects: Caddy's usual admin port, and what
/// [`protect_ports`] added.
pub(crate) fn protected_ports() -> Vec<u16> {
    let mut ports = vec![CADDY_ADMIN_PORT];
    ports.extend(PROTECTED_PORTS.get().into_iter().flatten().copied());
    ports
}

/// Whether an app's upstream (`host:port`) is Caddy's own admin address, or
/// one of this machine's protected ports (Bottleship's own, Caddy's admin)
/// on a local name: published through the gate it would show Caddy's admin
/// API (its proxy key and secrets) to whoever may add apps.
pub fn upstream_is_protected(upstream: &str) -> bool {
    upstream_is_protected_with(
        upstream,
        &protected_ports(),
        CADDY_ADMIN.get().map(|(host, port)| (host.as_str(), *port)),
    )
}

/// [`upstream_is_protected`], and also judged on what the name resolves to
/// now, as widgets are ([`vet`]): a name that points at this machine, or at
/// Caddy's admin address, on a protected port is refused. A name that
/// doesn't resolve yet is judged on the name only (the app may not be up).
/// Checked when an app is saved and before every send to Caddy.
pub async fn upstream_reaches_protected(upstream: &str) -> bool {
    if upstream_is_protected(upstream) {
        return true;
    }
    let Some((host, port)) = upstream.trim().rsplit_once(':') else {
        return false;
    };
    let Ok(port) = port.parse::<u16>() else {
        return false;
    };
    let host = host.trim_matches(['[', ']']);
    matches!(vet(host, port).await, Err(FetchError::NotAllowed))
}

/// Whether a host's last part is written as a number, decimal or `0x`. The
/// host is given in lower case, without a trailing dot.
pub(crate) fn ends_in_a_number(host: &str) -> bool {
    let last = host.rsplit('.').next().unwrap_or_default();
    !last.is_empty() && (last.bytes().all(|b| b.is_ascii_digit()) || last.starts_with("0x"))
}

/// [`upstream_is_protected`], with what is protected given.
fn upstream_is_protected_with(
    upstream: &str,
    ports: &[u16],
    caddy_admin: Option<(&str, u16)>,
) -> bool {
    let Some((host, port)) = upstream.trim().rsplit_once(':') else {
        return false;
    };
    let Ok(port) = port.parse::<u16>() else {
        return false;
    };
    let host = host
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();
    // A name whose last part is a number but that isn't a plain address
    // (`127.1`, `2130706433`, `0x7f.1`, `127.000.0.1`): resolvers read these
    // differently (some as 127.0.0.1), so none is allowed.
    if ends_in_a_number(&host) && host.parse::<IpAddr>().is_err() {
        return true;
    }
    let is_admin = caddy_admin
        .is_some_and(|(name, admin_port)| admin_port == port && name.eq_ignore_ascii_case(&host));
    let local = host == "localhost"
        || host.ends_with(".localhost")
        || host == "0.0.0.0"
        || host == "::"
        || host
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.to_canonical().is_loopback() || ip.is_unspecified());
    is_admin || (local && ports.contains(&port))
}

/// Why an address is not allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forbidden {
    /// A link-local address (`169.254.0.0/16`, `fe80::/10`): where cloud
    /// machines keep their secrets, and nothing an app lives at.
    LinkLocal,
    /// This machine itself, on a port that is Bottleship's own or Caddy's admin.
    OwnBackRoom,
}

/// Whether Bottleship may ask this address and port, judged on the address the
/// name resolved to (a name can point anywhere). Other home addresses, and
/// this machine on other ports, are fine: apps on the same machine are
/// normal. `protected`: the ports to keep out of on this machine.
// Its own rules, not `on_internet`: home addresses are allowed on purpose.
pub fn forbidden(ip: IpAddr, port: u16, protected: &[u16]) -> Option<Forbidden> {
    let ip = ip.to_canonical();
    // NAT64 (#139): 64:ff9b::/96 carries an IPv4 address in its last 32
    // bits, and reaches it, so it is judged as that address. The local-use
    // range 64:ff9b:1::/48 places it as each network chooses and is never on
    // the internet, so it is refused whole.
    if let IpAddr::V6(v6) = ip {
        let segments = v6.segments();
        if segments[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
            let [a, b] = segments[6].to_be_bytes();
            let [c, d] = segments[7].to_be_bytes();
            return forbidden(
                IpAddr::V4(std::net::Ipv4Addr::new(a, b, c, d)),
                port,
                protected,
            );
        }
        if segments[..3] == [0x64, 0xff9b, 1] {
            return Some(Forbidden::LinkLocal);
        }
    }
    let link_local = match ip {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => {
            // The cloud metadata address on IPv6 (AWS) too.
            v6.segments()[0] & 0xffc0 == 0xfe80
                || v6 == Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254)
        }
    };
    if link_local {
        return Some(Forbidden::LinkLocal);
    }
    // `0.0.0.0` reaches this machine too.
    ((ip.is_loopback() || ip.is_unspecified()) && protected.contains(&port))
        .then_some(Forbidden::OwnBackRoom)
}

/// Looks the name up with `resolve` and refuses if any answer is
/// forbidden. Gives the addresses to connect to, so what was checked is
/// what is used (a second lookup could answer differently).
///
/// On a protected port, this machine's own addresses are refused too, and so
/// are `back_rooms` (where Caddy's admin answers when it is another
/// container).
pub async fn vet_with<F, Fut>(
    host: &str,
    port: u16,
    protected: &[u16],
    back_rooms: &[IpAddr],
    resolve: F,
) -> Result<Vec<SocketAddr>, FetchError>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = std::io::Result<Vec<IpAddr>>>,
{
    let found = resolve(host.to_string())
        .await
        .map_err(|error| FetchError::Unreachable(error.kind().to_string()))?;
    if found.is_empty() {
        return Err(FetchError::Unreachable("no address".into()));
    }
    if found
        .iter()
        .any(|ip| forbidden(*ip, port, protected).is_some())
    {
        return Err(FetchError::NotAllowed);
    }
    if protected.contains(&port)
        && found
            .iter()
            .any(|ip| back_rooms.contains(&ip.to_canonical()) || is_this_machine(*ip))
    {
        return Err(FetchError::NotAllowed);
    }
    Ok(found
        .into_iter()
        .map(|ip| SocketAddr::new(ip, port))
        .collect())
}

/// Where Caddy's admin answers, if it is reached over the network (see
/// [`protect_caddy_admin`]).
pub fn caddy_admin() -> Option<(&'static str, u16)> {
    CADDY_ADMIN.get().map(|(host, port)| (host.as_str(), *port))
}

/// [`vet_with`], using the system's name lookup.
pub async fn vet(host: &str, port: u16) -> Result<Vec<SocketAddr>, FetchError> {
    vet_using(host, port, caddy_admin(), |name, port| async move {
        Ok(tokio::net::lookup_host((name.as_str(), port))
            .await?
            .map(|found| found.ip())
            .collect())
    })
    .await
}

/// [`vet`], with every name it looks up asked of `lookup`: the host, and, on
/// Caddy's admin port, Caddy's own name (`caddy`, from [`caddy_admin`]),
/// also when the host is a plain number. An import gives a lookup that is
/// limited in time and threads ([`crate::dashboards::check`]).
pub async fn vet_using<F, Fut>(
    host: &str,
    port: u16,
    caddy: Option<(&str, u16)>,
    lookup: F,
) -> Result<Vec<SocketAddr>, FetchError>
where
    F: Fn(String, u16) -> Fut,
    Fut: Future<Output = std::io::Result<Vec<IpAddr>>>,
{
    // Where Caddy's admin answers, if it is reached over the network and this
    // is its port. When the lookup fails, the last addresses found stand in;
    // with none ever found, the port is refused (it fails closed).
    let mut back_rooms = Vec::new();
    if let Some((caddy, caddy_port)) = caddy
        && caddy_port == port
    {
        match lookup(caddy.to_string(), port).await {
            Ok(found) => {
                back_rooms.extend(found.into_iter().map(|ip| ip.to_canonical()));
                if let Ok(mut known) = CADDY_ADMIN_SEEN.lock() {
                    known.clone_from(&back_rooms);
                }
            }
            Err(_) => match CADDY_ADMIN_SEEN.lock() {
                Ok(known) if !known.is_empty() => back_rooms.clone_from(&known),
                _ => return Err(FetchError::NotAllowed),
            },
        }
    }
    vet_with(host, port, &protected_ports(), &back_rooms, |name| {
        lookup(name, port)
    })
    .await
}

/// The request as `hyper` sends it, or `None` if anything in it can't be
/// sent as it is (a line break in a header could smuggle extra lines in).
fn build(address: &AppAddress, request: &Request<'_>) -> Option<hyper::Request<Full<Bytes>>> {
    // A path, or nothing (or only a query): the address itself (a feed).
    if !(request.path.is_empty() || request.path.starts_with(['/', '?'])) {
        return None;
    }
    let method = Method::from_bytes(request.method.as_bytes()).ok()?;
    // The address itself keeps its trailing `/` (`https://site/feed/`):
    // redirects aren't followed, so the exact address is asked.
    let slash = if address.slash && (request.path.is_empty() || request.path.starts_with('?')) {
        "/"
    } else {
        ""
    };
    let joined = format!("{}{slash}{}", address.base, request.path);
    let joined = if joined.starts_with('/') {
        joined
    } else {
        ["/", joined.as_str()].concat()
    };
    let target: Uri = joined.parse().ok()?;
    // Only a path and query: never a scheme or host of its own.
    if target.scheme().is_some() || target.authority().is_some() {
        return None;
    }
    let mut built = hyper::Request::builder()
        .method(method)
        .uri(target)
        .header(HOST, HeaderValue::from_str(&address.host_header()).ok()?)
        .header(CONNECTION, "close")
        .header(USER_AGENT, "Bottleship");
    // JSON unless the caller asks for something else (a picture).
    if !request
        .headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("accept"))
    {
        built = built.header(ACCEPT, "application/json");
    }
    for (name, value) in request.headers {
        built = built.header(
            HeaderName::from_bytes(name.as_bytes()).ok()?,
            HeaderValue::from_str(value).ok()?,
        );
    }
    let body = match (request.json, request.form) {
        (Some(_), Some(_)) => return None,
        (Some(json), None) => {
            built = built.header(CONTENT_TYPE, "application/json");
            json
        }
        (None, Some(form)) => {
            built = built.header(CONTENT_TYPE, "application/x-www-form-urlencoded");
            form
        }
        (None, None) => "",
    };
    let body = Bytes::copy_from_slice(body.as_bytes());
    built.body(Full::new(body)).ok()
}

/// Stops the connection's task when the exchange ends, however it ends
/// (an answer, an error, or the time limit).
struct StopOnDrop(tokio::task::JoinHandle<()>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Why an exchange over an open connection failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExchangeFailed {
    /// The answer wasn't HTTP, or the connection broke before it came.
    NotHttp,
}

/// One HTTP/1.1 request over an open connection (TCP, or a socket file for
/// Caddy), with `hyper`. Gives the status, and the body if it was whole and
/// at most `max` bytes (`None` if it was cut off or bigger).
pub async fn exchange<S>(
    stream: S,
    request: hyper::Request<Full<Bytes>>,
    max: usize,
) -> Result<(u16, Option<Bytes>), ExchangeFailed>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (status, _, body) = exchange_with_headers(stream, request, max).await?;
    Ok((status, body))
}

/// [`exchange`], keeping the answer's headers too.
pub async fn exchange_with_headers<S>(
    stream: S,
    request: hyper::Request<Full<Bytes>>,
    max: usize,
) -> Result<(u16, hyper::HeaderMap, Option<Bytes>), ExchangeFailed>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|_| ExchangeFailed::NotHttp)?;
    let _connection = StopOnDrop(tokio::spawn(async move {
        // Its errors show up in the answer below.
        let _ = connection.await;
    }));
    let answer = sender
        .send_request(request)
        .await
        .map_err(|_| ExchangeFailed::NotHttp)?;
    let status = answer.status().as_u16();
    let headers = answer.headers().clone();
    let body = Limited::new(answer.into_body(), max)
        .collect()
        .await
        .ok()
        .map(http_body_util::Collected::to_bytes);
    Ok((status, headers, body))
}

/// Sends one request and reads the whole answer. An `https://` address is
/// checked against the system's trusted certificates.
pub async fn send(address: &AppAddress, request: &Request<'_>) -> Result<Answer, FetchError> {
    send_trusting(address, request, None).await
}

/// [`send`], for an `https://` app whose own certificate the admin confirmed
/// (step 29): only the certificate with this SHA-256 fingerprint is
/// accepted, checked while connecting, before anything is sent. `None`: the
/// system's trusted certificates.
pub async fn send_trusting(
    address: &AppAddress,
    request: &Request<'_>,
    trusted: Option<&[u8]>,
) -> Result<Answer, FetchError> {
    let request = build(address, request).ok_or(FetchError::BadHeader)?;
    let asked = async {
        let places = vet(&address.host, address.port).await?;
        let stream = TcpStream::connect(&places[..])
            .await
            .map_err(|error| FetchError::Unreachable(error.kind().to_string()))?;
        let (status, headers, body) = if address.secure {
            let tls = tls_to(address, stream, trusted).await?;
            exchange_with_headers(tls, request, MAX_ANSWER_BYTES).await
        } else {
            exchange_with_headers(stream, request, MAX_ANSWER_BYTES).await
        }
        .map_err(|_| FetchError::BadAnswer)?;
        // Cut off or too big: refused, never half-read.
        let body = body.ok_or(FetchError::BadAnswer)?;
        Ok(Answer {
            status,
            body: String::from_utf8_lossy(&body).into_owned(),
            headers: kept_headers(&headers),
        })
    };
    tokio::time::timeout(WAIT, asked)
        .await
        .map_err(|_| FetchError::TimedOut)?
}

/// [`send_trusting`] for an answer that takes its time or isn't text: waits
/// up to `wait` and gives the exact bytes, at most `max` (Portainer passing on
/// a download, or a container's output). Same rules otherwise.
pub async fn send_long(
    address: &AppAddress,
    request: &Request<'_>,
    trusted: Option<&[u8]>,
    wait: Duration,
    max: usize,
) -> Result<(u16, Bytes), FetchError> {
    let request = build(address, request).ok_or(FetchError::BadHeader)?;
    // Connecting never takes longer than elsewhere; only the answer may.
    let connect = async {
        let places = vet(&address.host, address.port).await?;
        TcpStream::connect(&places[..])
            .await
            .map_err(|error| FetchError::Unreachable(error.kind().to_string()))
    };
    let stream = tokio::time::timeout(WAIT, connect)
        .await
        .map_err(|_| FetchError::TimedOut)??;
    let asked = async {
        let (status, body) = if address.secure {
            let tls = tls_to(address, stream, trusted).await?;
            exchange(tls, request, max).await
        } else {
            exchange(stream, request, max).await
        }
        .map_err(|_| FetchError::BadAnswer)?;
        Ok((status, body.ok_or(FetchError::BadAnswer)?))
    };
    tokio::time::timeout(wait, asked)
        .await
        .map_err(|_| FetchError::TimedOut)?
}

/// One `GET`, giving the status and the answer's exact bytes (up to `max`;
/// `None` if cut off or bigger). For files that aren't text (the library's
/// plugin zips, step 32). Same rules as [`send_trusting`].
pub async fn get_bytes(
    address: &AppAddress,
    path: &str,
    max: usize,
    trusted: Option<&[u8]>,
    wait: Duration,
) -> Result<(u16, Option<Vec<u8>>), FetchError> {
    download(address, path, &[], max, trusted, wait)
        .await
        .map(|got| (got.status, got.body))
}

/// What [`download`] got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Downloaded {
    pub status: u16,
    /// A redirect's `Location`, as sent.
    pub location: Option<String>,
    pub body: Option<Vec<u8>>,
}

/// [`get_bytes`] with request headers (a Git host's read token), keeping a
/// redirect's address so the caller can decide whether to follow it.
pub async fn download(
    address: &AppAddress,
    path: &str,
    headers: &[(&str, &str)],
    max: usize,
    trusted: Option<&[u8]>,
    wait: Duration,
) -> Result<Downloaded, FetchError> {
    download_from(address, path, headers, max, trusted, wait, false).await
}

/// [`download`] from a service on the internet only (an RDAP registry a
/// redirect named, #139): an address at home (the admin's extra home
/// networks too), on this machine or reserved is refused, judged on the same
/// addresses connected to.
pub async fn download_public(
    address: &AppAddress,
    path: &str,
    max: usize,
    wait: Duration,
) -> Result<Downloaded, FetchError> {
    download_from(address, path, &[], max, None, wait, true).await
}

async fn download_from(
    address: &AppAddress,
    path: &str,
    headers: &[(&str, &str)],
    max: usize,
    trusted: Option<&[u8]>,
    wait: Duration,
    public_only: bool,
) -> Result<Downloaded, FetchError> {
    let request = build(
        address,
        &Request {
            method: "GET",
            path,
            headers,
            json: None,
            form: None,
        },
    )
    .ok_or(FetchError::BadHeader)?;
    let asked = async {
        let places = vet(&address.host, address.port).await?;
        let home = HOME_NETWORKS.get().map_or(&[][..], Vec::as_slice);
        if public_only
            && places
                .iter()
                .any(|place| crate::updates::is_inside(place.ip(), home))
        {
            return Err(FetchError::NotAllowed);
        }
        let stream = TcpStream::connect(&places[..])
            .await
            .map_err(|error| FetchError::Unreachable(error.kind().to_string()))?;
        let (status, answer_headers, body) = if address.secure {
            let tls = tls_to(address, stream, trusted).await?;
            exchange_with_headers(tls, request, max).await
        } else {
            exchange_with_headers(stream, request, max).await
        }
        .map_err(|_| FetchError::BadAnswer)?;
        let location = answer_headers
            .get(hyper::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        Ok(Downloaded {
            status,
            location,
            body: body.map(Vec::from),
        })
    };
    tokio::time::timeout(wait, asked)
        .await
        .map_err(|_| FetchError::TimedOut)?
}

/// [`download`] through an HTTP proxy the admin named (a web check's
/// setting): a plain `http://` target is asked with its whole address on the
/// request line; an `https://` one through a `CONNECT` tunnel, with the TLS
/// handshake and its certificate check made here, not by the proxy. The proxy
/// is vetted like any address; the target's name is resolved by the proxy, so
/// a literal address Bottleship never asks is refused here instead.
pub async fn download_via_proxy(
    proxy: &AppAddress,
    address: &AppAddress,
    path: &str,
    max: usize,
    trusted: Option<&[u8]>,
    wait: Duration,
) -> Result<Downloaded, FetchError> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    if proxy.secure || !proxy.base.is_empty() {
        return Err(FetchError::NotAllowed);
    }
    if let Ok(ip) = address.host.trim_matches(['[', ']']).parse::<IpAddr>()
        && forbidden(ip, address.port, &[]).is_some()
    {
        return Err(FetchError::NotAllowed);
    }
    let mut request = build(
        address,
        &Request {
            method: "GET",
            path,
            headers: &[],
            json: None,
            form: None,
        },
    )
    .ok_or(FetchError::BadHeader)?;
    let asked = async {
        let places = vet(&proxy.host, proxy.port).await?;
        let mut stream = TcpStream::connect(&places[..])
            .await
            .map_err(|error| FetchError::Unreachable(error.kind().to_string()))?;
        let (status, answer_headers, body) = if address.secure {
            let host = address.host_header();
            let ask = format!(
                "CONNECT {host} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Bottleship\r\n\r\n"
            );
            stream
                .write_all(ask.as_bytes())
                .await
                .map_err(|error| FetchError::Unreachable(error.kind().to_string()))?;
            // The proxy's answer, up to its blank line and no further: the
            // tunnel's own bytes start right after it.
            let mut head = Vec::new();
            let mut one = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") {
                if head.len() > 8 * 1024
                    || stream
                        .read(&mut one)
                        .await
                        .map_err(|_| FetchError::BadAnswer)?
                        == 0
                {
                    return Err(FetchError::BadAnswer);
                }
                head.push(one[0]);
            }
            let line = head.split(|byte| *byte == b'\r').next().unwrap_or_default();
            let line = String::from_utf8_lossy(line);
            let mut words = line.split(' ');
            let good = words
                .next()
                .is_some_and(|version| version.starts_with("HTTP/1."))
                && words.next() == Some("200");
            if !good {
                return Err(FetchError::Unreachable(
                    "the proxy refused the tunnel".into(),
                ));
            }
            let tls = tls_to(address, stream, trusted).await?;
            exchange_with_headers(tls, request, max).await
        } else {
            let line = request
                .uri()
                .path_and_query()
                .map_or("/", hyper::http::uri::PathAndQuery::as_str);
            let whole: Uri = format!("http://{}{line}", address.host_header())
                .parse()
                .map_err(|_| FetchError::BadHeader)?;
            *request.uri_mut() = whole;
            let got = exchange_with_headers(stream, request, max).await;
            // A 407 is the proxy's own answer, never the app's: a proxy that
            // wants a password must not make every check look up.
            if matches!(got, Ok((407, _, _))) {
                return Err(FetchError::Unreachable("the proxy wants a password".into()));
            }
            got
        }
        .map_err(|_| FetchError::BadAnswer)?;
        let location = answer_headers
            .get(hyper::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        Ok(Downloaded {
            status,
            location,
            body: body.map(Vec::from),
        })
    };
    tokio::time::timeout(wait, asked)
        .await
        .map_err(|_| FetchError::TimedOut)?
}

/// The SHA-256 fingerprint of the certificate an `https://` app shows, for
/// the admin to confirm (step 29). Nothing is sent: the connection ends
/// after the handshake.
pub async fn certificate_of(address: &AppAddress) -> Result<Vec<u8>, FetchError> {
    handshake(address)
        .await?
        .seen()
        .ok_or(FetchError::BadAnswer)
}

/// When the certificate an `https://` app shows runs out, in Unix seconds
/// (Status, 0.0.5). Read with x509-parser; nothing is sent over the
/// connection, and the certificate isn't judged, only read.
pub async fn certificate_runs_out(address: &AppAddress) -> Result<i64, FetchError> {
    let der = handshake(address)
        .await?
        .der()
        .ok_or(FetchError::BadAnswer)?;
    let (_, certificate) =
        x509_parser::parse_x509_certificate(&der).map_err(|_| FetchError::BadAnswer)?;
    Ok(certificate.validity().not_after.timestamp())
}

/// A TLS handshake with any certificate accepted, keeping what was shown.
async fn handshake(address: &AppAddress) -> Result<std::sync::Arc<Pinned>, FetchError> {
    let asked = async {
        let places = vet(&address.host, address.port).await?;
        let stream = TcpStream::connect(&places[..])
            .await
            .map_err(|error| FetchError::Unreachable(error.kind().to_string()))?;
        let verifier = std::sync::Arc::new(Pinned::new(None));
        let config = pinned_config(verifier.clone())?;
        let name = server_name(address)?;
        tokio_rustls::TlsConnector::from(config)
            .connect(name, stream)
            .await
            .map_err(|error| FetchError::Unreachable(format!("TLS: {error}")))?;
        Ok(verifier)
    };
    tokio::time::timeout(WAIT, asked)
        .await
        .map_err(|_| FetchError::TimedOut)?
}

fn server_name(address: &AppAddress) -> Result<rustls_pki_types::ServerName<'static>, FetchError> {
    rustls_pki_types::ServerName::try_from(address.host.clone())
        .map_err(|_| FetchError::Unreachable("odd name".to_string()))
}

async fn tls_to(
    address: &AppAddress,
    stream: TcpStream,
    trusted: Option<&[u8]>,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>, FetchError> {
    let config = match trusted {
        None => https_config().map_err(FetchError::Unreachable)?,
        Some(fingerprint) => {
            pinned_config(std::sync::Arc::new(Pinned::new(Some(fingerprint.to_vec()))))?
        }
    };
    let name = server_name(address)?;
    tokio_rustls::TlsConnector::from(config)
        .connect(name, stream)
        .await
        .map_err(|error| {
            // The pinned verifier's own refusal, found by its type, not its
            // words (review, 2026-11-18).
            let pinned_refused = error
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<rustls::Error>())
                .is_some_and(|inner| {
                    matches!(
                        inner,
                        rustls::Error::InvalidCertificate(
                            rustls::CertificateError::ApplicationVerificationFailure
                        )
                    )
                });
            if trusted.is_some() && pinned_refused {
                FetchError::CertificateChanged
            } else {
                FetchError::Unreachable(format!("TLS: {error}"))
            }
        })
}

fn pinned_config(
    verifier: std::sync::Arc<Pinned>,
) -> Result<std::sync::Arc<rustls::ClientConfig>, FetchError> {
    let config = rustls::ClientConfig::builder_with_provider(verifier.provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|error| FetchError::Unreachable(error.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(std::sync::Arc::new(config))
}

/// Accepts exactly one certificate, by its SHA-256 fingerprint; with none
/// given, accepts any and remembers it (only for [`certificate_of`], which
/// sends nothing). The handshake's own signatures are still checked.
#[derive(Debug)]
struct Pinned {
    fingerprint: Option<Vec<u8>>,
    seen: std::sync::Mutex<Option<Vec<u8>>>,
    der: std::sync::Mutex<Option<Vec<u8>>>,
    provider: std::sync::Arc<rustls::crypto::CryptoProvider>,
}

impl Pinned {
    fn new(fingerprint: Option<Vec<u8>>) -> Self {
        Self {
            fingerprint,
            seen: std::sync::Mutex::new(None),
            der: std::sync::Mutex::new(None),
            provider: std::sync::Arc::new(rustls::crypto::ring::default_provider()),
        }
    }

    fn seen(&self) -> Option<Vec<u8>> {
        self.seen.lock().ok().and_then(|seen| seen.clone())
    }

    fn der(&self) -> Option<Vec<u8>> {
        self.der.lock().ok().and_then(|der| der.clone())
    }
}

impl rustls::client::danger::ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &rustls_pki_types::CertificateDer<'_>,
        _intermediates: &[rustls_pki_types::CertificateDer<'_>],
        _server_name: &rustls_pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls_pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        use sha2::Digest;
        let got = sha2::Sha256::digest(end_entity.as_ref()).to_vec();
        if let Ok(mut seen) = self.seen.lock() {
            *seen = Some(got.clone());
        }
        if let Ok(mut der) = self.der.lock() {
            *der = Some(end_entity.as_ref().to_vec());
        }
        let accepted = match &self.fingerprint {
            None => true,
            Some(wanted) => subtle::ConstantTimeEq::ct_eq(got.as_slice(), wanted.as_slice()).into(),
        };
        if accepted {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls_pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls_pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    #[tokio::test]
    async fn an_upstream_is_also_judged_on_what_it_resolves_to() {
        // `localhost` resolves to this machine: refused on a protected port
        // by name already, and the resolved check agrees.
        assert!(upstream_reaches_protected("localhost:2019").await);
        // A name that doesn't resolve is judged on the name only.
        assert!(!upstream_reaches_protected("jellyfin.invalid:8096").await);
        assert!(!upstream_reaches_protected("").await);
    }

    #[test]
    fn an_upstream_on_caddys_admin_address_or_a_protected_local_port_is_refused() {
        let admin = Some(("caddy", 2019));
        for bad in [
            "caddy:2019",
            "CADDY:2019",
            "localhost:2019",
            "127.0.0.1:8585",
            "[::1]:2019",
            "0.0.0.0:8585",
            // Number-shaped names resolvers may read as 127.0.0.1.
            "127.1:2019",
            "2130706433:2019",
            "0x7f.1:8585",
            "127.000.0.1:2019",
            "0x7f000001:80",
        ] {
            assert!(
                upstream_is_protected_with(bad, &[2019, 8585], admin),
                "{bad}"
            );
        }
        for fine in [
            "caddy:8096",
            "jellyfin:2019",
            "localhost:8096",
            "nas:8585",
            "x",
        ] {
            assert!(
                !upstream_is_protected_with(fine, &[2019, 8585], admin),
                "{fine}"
            );
        }
    }

    #[test]
    fn cookies_are_checked_one_of_each_name() {
        let answer = Answer {
            status: 204,
            body: String::new(),
            headers: [
                ("set-cookie", "SID=first; path=/"),
                ("set-cookie", "OTHER=x1; HttpOnly"),
                ("set-cookie", "SID=second; path=/"),
                ("set-cookie", "GONE=; Max-Age=0"),
                ("set-cookie", "bad name=1"),
                ("set-cookie", "Q=a\"b"),
                ("set-cookie", "C=a,b"),
                ("x-other", "SID=nope"),
            ]
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect(),
        };
        assert_eq!(
            answer.cookies(),
            vec![
                ("OTHER".to_string(), "x1".to_string()),
                ("SID".to_string(), "second".to_string()),
            ]
        );
        let long = Answer {
            status: 204,
            body: String::new(),
            headers: vec![("set-cookie".into(), format!("SID={}", "a".repeat(1025)))],
        };
        assert!(long.cookies().is_empty());
        assert_eq!(long.header("SET-COOKIE").map(str::len), Some(1029));
    }

    #[test]
    fn app_addresses_are_plain_http_on_the_home_network() {
        let at = |host: &str, port, base: &str| {
            Some(AppAddress {
                host: host.into(),
                port,
                base: base.trim_end_matches('/').into(),
                slash: base.ends_with('/'),
                secure: false,
            })
        };
        assert_eq!(
            AppAddress::parse("http://jellyfin:8096"),
            at("jellyfin", 8096, "")
        );
        assert_eq!(
            AppAddress::parse("HTTP://NAS:8080/sonarr/"),
            at("nas", 8080, "/sonarr/")
        );
        assert_eq!(
            AppAddress::parse("http://192.168.1.5"),
            at("192.168.1.5", 80, "")
        );
        assert_eq!(
            AppAddress::parse("http://[fd00::5]:81"),
            at("fd00::5", 81, "")
        );
        assert_eq!(
            AppAddress::parse("http://[fd00::5]:81")
                .unwrap()
                .to_string(),
            "http://[fd00::5]:81"
        );
        // https is only for app connections.
        let secure = AppAddress::parse_connection("https://proxmox.lan:8006/").unwrap();
        assert!(secure.secure);
        assert_eq!(secure.to_string(), "https://proxmox.lan:8006");
        assert_eq!(
            AppAddress::parse_connection("HTTPS://nas").unwrap().port,
            443
        );
        assert!(
            !AppAddress::parse_connection("http://nas:8080")
                .unwrap()
                .secure
        );
        for bad in [
            "https://jellyfin:8096",
            "ftp://x",
            "http://",
            "http://user:pw@host",
            "http://host:port",
            "http://host:0",
            "http://host/a?b",
            "http://host/../etc",
            "http://ho st",
            "javascript:alert(1)",
        ] {
            assert_eq!(AppAddress::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_machine_and_its_port_are_read_as_typed_or_not_at_all() {
        let read = |text: &str| name_and_port(text, false);
        let is = |host: &str, port: u16| Some((host.to_string(), port));
        assert_eq!(read("nas:8080"), is("nas", 8080));
        assert_eq!(read("NAS.lan"), is("nas.lan", 80));
        assert_eq!(read("nas:80"), is("nas", 80));
        assert_eq!(name_and_port("nas", true), is("nas", 443));
        assert_eq!(read("192.168.1.5:81"), is("192.168.1.5", 81));
        assert_eq!(read("[fd00::5]"), is("fd00::5", 80));
        assert_eq!(read("[FD00:0::5]:8080"), is("fd00:0::5", 8080));
        for bad in [
            // Without brackets nobody can tell where the port starts.
            "fd00::5:8080",
            "fd00::5",
            "::1",
            "[fd00::5",
            "[fd00::5]8080",
            "[nas]:80",
            "a:b:80",
            // Other ways to write an address, which would be changed.
            "127.1",
            "0x7f.0.0.1",
            "2130706433",
            "256.1.1.1",
            "",
            ":80",
            "nas:",
            "nas:0",
            "nas:65536",
            "nas:+80",
            "user@nas",
            "na s",
            "n\u{e4}s",
        ] {
            assert_eq!(read(bad), None, "{bad}");
        }
        // Both readers of addresses go by it.
        assert_eq!(AppAddress::parse("http://fd00::5:8080"), None);
        assert_eq!(AppAddress::parse_connection("https://fd00::5:8080/x"), None);
        assert!(AppAddress::parse("http://[fd00::5]:8080").is_some());
    }

    fn target(address: &str, path: &str) -> Option<String> {
        let address = AppAddress::parse_connection(address)?;
        let request = Request {
            method: "GET",
            path,
            headers: &[],
            json: None,
            form: None,
        };
        build(&address, &request).map(|built| built.uri().to_string())
    }

    #[test]
    fn a_feed_address_ending_in_a_slash_is_asked_exactly() {
        // WordPress and Ghost feeds answer `/feed` with a redirect, which
        // isn't followed: the typed `/feed/` is what is asked.
        let feed = |address| target(address, "");
        assert_eq!(
            feed("https://blog.example/feed/").as_deref(),
            Some("/feed/")
        );
        assert_eq!(feed("https://blog.example/rss/").as_deref(), Some("/rss/"));
        assert_eq!(feed("https://blog.example/feed").as_deref(), Some("/feed"));
        assert_eq!(feed("https://blog.example/").as_deref(), Some("/"));
        assert_eq!(feed("https://blog.example").as_deref(), Some("/"));
        assert_eq!(
            target("https://blog.example/feed/", "?page=2").as_deref(),
            Some("/feed/?page=2")
        );
        // Other reads join their own path to the address, as before.
        assert_eq!(
            target("http://nas:8989/sonarr/", "/api/v3/queue").as_deref(),
            Some("/sonarr/api/v3/queue")
        );
        assert_eq!(target("http://nas:8989/", "/api").as_deref(), Some("/api"));
        // The slash is kept when the address is saved and read back.
        let saved = AppAddress::parse_connection("https://blog.example/feed/")
            .unwrap()
            .to_string();
        assert_eq!(saved, "https://blog.example:443/feed/");
        assert_eq!(feed(&saved).as_deref(), Some("/feed/"));
    }

    #[test]
    fn feed_paths_may_hold_at_tilde_plus_and_plain_escapes() {
        for (address, asked) in [
            ("https://mastodon.social/@someone.rss", "/@someone.rss"),
            ("https://medium.com/feed/@writer", "/feed/@writer"),
            ("http://nas/~sam/feed.xml", "/~sam/feed.xml"),
            ("https://site.example/c++/feed", "/c++/feed"),
            ("https://site.example/caf%C3%A9/feed", "/caf%C3%A9/feed"),
            ("https://site.example/my%20news/", "/my%20news/"),
        ] {
            assert_eq!(target(address, "").as_deref(), Some(asked), "{address}");
        }
        // A name and password before the machine is still refused, and so
        // is an escape that would turn into `/`, `.`, `\\` or `%`.
        for (bad, character) in [
            ("https://user@site.example/feed", None),
            ("https://user:pw@site.example/@x", None),
            ("https://site.example/a%2Fb", Some('%')),
            ("https://site.example/%2e%2E/etc", Some('%')),
            ("https://site.example/a%5Cb", Some('%')),
            ("https://site.example/a%25", Some('%')),
            ("https://site.example/a%0Ab", Some('%')),
            ("https://site.example/a%zz", Some('%')),
            ("https://site.example/a%4", Some('%')),
            ("https://site.example/feed?format=rss", Some('?')),
            ("https://site.example?x", Some('?')),
            ("https://site.example/feed#top", Some('#')),
            ("https://site.example/a,b", Some(',')),
            ("https://site.example/a b", None),
        ] {
            assert_eq!(AppAddress::parse_connection(bad), None, "{bad}");
            assert_eq!(AppAddress::refused_character(bad), character, "{bad}");
        }
        assert_eq!(
            AppAddress::refused_character("https://site.example/@x"),
            None
        );
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn link_local_and_own_back_rooms_are_refused_and_other_home_addresses_are_not() {
        let guarded = [2019, 8585];
        for (address, port, why) in [
            ("169.254.169.254", 80, Forbidden::LinkLocal),
            ("169.254.0.1", 8096, Forbidden::LinkLocal),
            ("fe80::1", 80, Forbidden::LinkLocal),
            ("febf::1", 80, Forbidden::LinkLocal),
            ("::ffff:169.254.169.254", 80, Forbidden::LinkLocal),
            ("fd00:ec2::254", 80, Forbidden::LinkLocal),
            ("127.0.0.1", 2019, Forbidden::OwnBackRoom),
            ("127.0.0.1", 8585, Forbidden::OwnBackRoom),
            ("127.1.2.3", 8585, Forbidden::OwnBackRoom),
            ("::1", 2019, Forbidden::OwnBackRoom),
            ("0.0.0.0", 8585, Forbidden::OwnBackRoom),
            ("::ffff:127.0.0.1", 2019, Forbidden::OwnBackRoom),
            // NAT64 (#139): judged as the IPv4 address inside.
            ("64:ff9b::a9fe:a9fe", 80, Forbidden::LinkLocal),
            ("64:ff9b::7f00:1", 2019, Forbidden::OwnBackRoom),
            ("64:ff9b:1::7f00:1", 80, Forbidden::LinkLocal),
        ] {
            assert_eq!(
                forbidden(ip(address), port, &guarded),
                Some(why),
                "{address}:{port}"
            );
        }
        // The real widgets' places keep working.
        for (address, port) in [
            ("127.0.0.1", 8096),
            ("127.0.0.1", 8989),
            ("127.0.0.1", 7878),
            ("127.0.0.1", 8053),
            ("::1", 8096),
            ("192.168.1.5", 2019),
            ("192.168.104.2", 8585),
            ("fd00::5", 8080),
            ("169.253.1.1", 80),
            ("64:ff9b::c0a8:105", 8096),
        ] {
            assert_eq!(
                forbidden(ip(address), port, &guarded),
                None,
                "{address}:{port}"
            );
        }
    }

    #[tokio::test]
    async fn a_name_is_judged_by_what_it_resolves_to() {
        let guarded = [2019];
        let says = |answers: &'static [&'static str]| {
            move |_name: String| async move {
                Ok(answers.iter().map(|text| text.parse().unwrap()).collect())
            }
        };
        // An innocent-looking name that points at the metadata address, or
        // at Caddy's admin port, or only partly (one bad answer is enough).
        for (answers, port) in [
            (&["169.254.169.254"][..], 80),
            (&["127.0.0.1"][..], 2019),
            (&["192.168.1.5", "169.254.169.254"][..], 80),
        ] {
            let found = vet_with("nas.example", port, &guarded, &[], says(answers)).await;
            assert_eq!(found, Err(FetchError::NotAllowed), "{answers:?}");
        }
        // A good name gives back what to connect to.
        let found = vet_with("nas.example", 8096, &guarded, &[], says(&["192.168.1.5"]))
            .await
            .unwrap();
        assert_eq!(found, vec![SocketAddr::new(ip("192.168.1.5"), 8096)]);
        // A name that doesn't resolve is unreachable, not "not allowed".
        let none = vet_with("nope.example", 80, &guarded, &[], |_| async {
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        })
        .await;
        assert!(matches!(none, Err(FetchError::Unreachable(_))));
    }

    /// #130: Caddy's admin in another container, and this machine's own
    /// network address, are refused on the protected ports; elsewhere they
    /// are fine.
    #[tokio::test]
    async fn caddys_container_and_this_machines_address_are_back_rooms_too() {
        let guarded = [2019, 8585];
        let says = |answers: &'static [&'static str]| {
            move |_name: String| async move {
                Ok(answers.iter().map(|text| text.parse().unwrap()).collect())
            }
        };
        let caddy = [ip("172.18.0.3")];
        let refused = vet_with("caddy", 2019, &guarded, &caddy, says(&["172.18.0.3"])).await;
        assert_eq!(refused, Err(FetchError::NotAllowed));
        let other_caddy = vet_with("nas", 2019, &guarded, &caddy, says(&["192.168.1.9"])).await;
        assert!(other_caddy.is_ok(), "another machine's Caddy");
        let caddys_app = vet_with("caddy", 8096, &guarded, &caddy, says(&["172.18.0.3"])).await;
        assert!(caddys_app.is_ok(), "that container on another port");
        assert!(is_this_machine(ip("127.0.0.1")));
        assert!(
            !is_this_machine(ip("203.0.113.7")),
            "a documentation address"
        );
    }

    #[tokio::test]
    async fn sending_to_a_forbidden_address_never_connects() {
        for address in [
            "http://169.254.169.254",
            "http://127.0.0.1:2019",
            "http://[fe80::1]:80",
        ] {
            let address = AppAddress::parse(address).unwrap();
            assert_eq!(send(&address, &get()).await, Err(FetchError::NotAllowed));
        }
    }

    /// A pretend app: answers one request with `answer`, and gives back
    /// what it was sent.
    async fn app(answer: &'static [u8]) -> Option<(AppAddress, tokio::task::JoinHandle<String>)> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.ok()?;
        let port = listener.local_addr().ok()?.port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut seen = vec![0; 4096];
            let read = socket.read(&mut seen).await.unwrap();
            let seen = String::from_utf8_lossy(&seen[..read]).into_owned();
            let _ = socket.write_all(answer).await;
            let _ = socket.shutdown().await;
            seen
        });
        let address = AppAddress::parse(&format!("http://127.0.0.1:{port}")).unwrap();
        Some((address, server))
    }

    fn get() -> Request<'static> {
        Request {
            method: "GET",
            path: "/api",
            headers: &[],
            json: None,
            form: None,
        }
    }

    #[tokio::test]
    async fn a_plain_address_is_asked_through_a_proxy_with_its_whole_address() {
        let Some((proxy, seen)) = app(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await
        else {
            return;
        };
        let target = AppAddress::parse("http://app.example.org:8080").unwrap();
        let got = download_via_proxy(&proxy, &target, "/health?x=1", 100, None, WAIT)
            .await
            .unwrap();
        assert_eq!((got.status, got.body.as_deref()), (200, Some(&b"ok"[..])));
        let seen = seen.await.unwrap();
        assert!(
            seen.starts_with("GET http://app.example.org:8080/health?x=1 HTTP/1.1\r\n"),
            "{seen}"
        );
        assert!(
            seen.to_lowercase().contains("host: app.example.org:8080"),
            "{seen}"
        );
    }

    #[tokio::test]
    async fn a_proxy_that_wants_a_password_is_an_error_not_an_answer() {
        let Some((proxy, _)) =
            app(b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n").await
        else {
            return;
        };
        let target = AppAddress::parse("http://app.example.org").unwrap();
        let got = download_via_proxy(&proxy, &target, "/", 100, None, WAIT).await;
        assert_eq!(
            got,
            Err(FetchError::Unreachable("the proxy wants a password".into()))
        );
    }

    #[tokio::test]
    async fn a_secure_address_is_tunnelled_and_a_refused_tunnel_is_an_error() {
        let Some((proxy, seen)) = app(b"HTTP/1.1 403 Forbidden\r\n\r\n").await else {
            return;
        };
        let target = AppAddress::parse_connection("https://app.example.org").unwrap();
        let got = download_via_proxy(&proxy, &target, "/", 100, None, WAIT).await;
        assert!(matches!(got, Err(FetchError::Unreachable(_))), "{got:?}");
        assert!(
            seen.await
                .unwrap()
                .starts_with("CONNECT app.example.org:443 HTTP/1.1\r\n")
        );
    }

    #[tokio::test]
    async fn a_proxy_does_not_open_places_bottleship_never_asks() {
        let proxy = AppAddress::parse("http://127.0.0.1:3128").unwrap();
        for target in ["http://169.254.169.254", "http://[fe80::1]:80"] {
            let target = AppAddress::parse(target).unwrap();
            assert_eq!(
                download_via_proxy(&proxy, &target, "/", 100, None, WAIT)
                    .await
                    .unwrap_err(),
                FetchError::NotAllowed
            );
        }
        // And a proxy is plain http with no path.
        let secure = AppAddress::parse_connection("https://proxy.example.org").unwrap();
        let target = AppAddress::parse("http://app.example.org").unwrap();
        assert!(
            download_via_proxy(&secure, &target, "/", 100, None, WAIT)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn answers_with_a_length_or_in_chunks_are_read() {
        let Some((address, _)) = app(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello").await
        else {
            return;
        };
        assert_eq!(send(&address, &get()).await.unwrap().body, "hello");
        // A character split across two chunks is joined before decoding.
        let Some((address, _)) = app(
            b"HTTP/1.1 401 Unauthorized\r\nTransfer-Encoding: chunked\r\n\r\n1\r\n\xc3\r\n2\r\n\xa9x\r\n0\r\n\r\n",
        )
        .await
        else {
            return;
        };
        let answer = send(&address, &get()).await.unwrap();
        assert_eq!((answer.status, answer.body.as_str()), (401, "éx"));
    }

    #[tokio::test]
    async fn a_cut_off_or_odd_answer_is_refused_never_half_read() {
        for odd in [
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nab"[..],
            &b"garbage\r\n\r\n"[..],
        ] {
            let Some((address, _)) = app(odd).await else {
                return;
            };
            assert_eq!(
                send(&address, &get()).await,
                Err(FetchError::BadAnswer),
                "{}",
                String::from_utf8_lossy(odd)
            );
        }
    }

    #[tokio::test]
    async fn an_answer_too_big_is_refused() {
        let big: &'static [u8] = Box::leak(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                MAX_ANSWER_BYTES + 1,
                "x".repeat(MAX_ANSWER_BYTES + 1)
            )
            .into_bytes()
            .into_boxed_slice(),
        );
        let Some((address, _)) = app(big).await else {
            return;
        };
        assert_eq!(send(&address, &get()).await, Err(FetchError::BadAnswer));
    }

    #[tokio::test]
    async fn a_redirect_is_not_followed() {
        let Some((address, _)) =
            app(b"HTTP/1.1 302 Found\r\nLocation: http://elsewhere/\r\nContent-Length: 0\r\n\r\n")
                .await
        else {
            return;
        };
        assert_eq!(send(&address, &get()).await.unwrap().status, 302);
    }

    #[tokio::test]
    async fn a_line_break_in_a_header_is_never_sent() {
        let address = AppAddress::parse("http://127.0.0.1:9").unwrap();
        let request = Request {
            method: "GET",
            path: "/api",
            headers: &[("X-Api-Key", "abc\r\nX-Evil: 1")],
            json: None,
            form: None,
        };
        assert_eq!(send(&address, &request).await, Err(FetchError::BadHeader));
    }

    #[tokio::test]
    async fn a_real_exchange_over_a_socket() {
        let Ok(listener) = tokio::net::TcpListener::bind("127.0.0.1:0").await else {
            return;
        };
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut seen = vec![0; 4096];
            let read = socket.read(&mut seen).await.unwrap();
            let seen = String::from_utf8_lossy(&seen[..read]).into_owned();
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
                .await
                .unwrap();
            seen
        });
        let address = AppAddress::parse(&format!("http://127.0.0.1:{port}/sonarr")).unwrap();
        let answer = send(
            &address,
            &Request {
                method: "GET",
                path: "/api/v3/calendar?start=2026-11-13",
                headers: &[("X-Api-Key", "k1")],
                json: None,
                form: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(answer.body, "{}");
        let seen = server.await.unwrap();
        assert!(seen.starts_with("GET /sonarr/api/v3/calendar?start=2026-11-13 HTTP/1.1\r\n"));
        let seen = seen.to_ascii_lowercase();
        assert!(seen.contains(&format!("host: 127.0.0.1:{port}\r\n")));
        assert!(seen.contains("x-api-key: k1\r\n"));
        assert!(seen.contains("connection: close\r\n"));
    }
}
