//! Connecting Bottleship to Caddy (roadmap step 11).
//!
//! Decided (2026-11-13):
//!
//! - Bottleship never becomes something Caddy needs to stay up. The owner adds one
//!   line to their own Caddyfile, `import /etc/caddy/bottleship/*.caddy`. Bottleship
//!   writes plain, readable Caddyfile text into that folder and asks Caddy to
//!   reload. If Caddy refuses, Bottleship puts the old file back. If Bottleship stops,
//!   Caddy keeps the files it has and carries on.
//! - Bottleship lives at the main domain (`example.com`); its websites at their own
//!   addresses (`blog.example.com`).
//! - Apps already in the Caddyfile are listed, and changed only when the
//!   admin asks, and only where the server allows it ([`edit`], #515).
//!
//! How Caddy proves a request came through it: Bottleship's snippet makes Caddy
//! add a random key (see [`crate::net::arrival`]), plus the visitor's real
//! address (Caddy's `{client_ip}`, which respects Caddy's own
//! `trusted_proxies`, e.g. for Cloudflare) and whether they used https.
//!
//! Where things are is decided by whoever runs Bottleship (environment variables,
//! see [`CaddyPaths`]), not in the browser: a web page can choose the domain,
//! but never which files Bottleship writes or where Caddy's admin API is.

pub mod admin;
pub mod bring;
pub mod caddyfile;
pub mod edge;
pub mod edit;
pub mod found;
pub mod home_trust;
pub mod layout;
pub mod other_proxies;
pub mod outside;
pub mod pihole;
pub mod self_test;
mod tunnel_watch;

use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension};
use tokio::sync::Mutex;

pub use admin::{AdminAddress, AdminError};
pub use caddyfile::{ExistingSite, Reading};
pub use home_trust::{Distrust, HomeTrust, OutsideVerdict, SeenVisit};

use crate::auth::{
    AdminSession, AuthError, Event, TwoStepAdminSession, record_admin_change, record_system_change,
};
use crate::db::Db;
use crate::sites::{AddressRefused, check_address};

/// How to get and run the setup script (#513), from the Bottleship running now.
pub const SETUP_COMMAND: &str =
    "podman exec bottleship bottleship setup-script > setup.sh\nsh setup.sh";
/// The way back to home-network mode, run on the server.
pub const OFFLINE_COMMAND: &str = "bottleship offline";
/// The same, for Bottleship in a container.
pub const OFFLINE_COMMAND_CONTAINER: &str = "podman exec bottleship bottleship offline    # with Docker: docker exec bottleship bottleship offline";

/// The line an app's block in the owner's Caddyfile needs for the login gate.
pub const GATE_IMPORT_LINE: &str = "import bottleship_gate";

/// The file Bottleship writes in the folder. One file, so what Bottleship adds to Caddy
/// is all in one place to read.
pub const SNIPPET_FILE: &str = "bottleship.caddy";
/// The biggest Caddyfile Bottleship reads.
const MAX_CADDYFILE_BYTES: u64 = 1024 * 1024;

const DOMAIN_SETTING: &str = "caddy_domain";
pub(crate) const KEY_SETTING: &str = "caddy_proxy_key";
/// The domain Caddy last accepted Bottleship's snippet for. Empty after a change
/// of domain, until it is sent again.
const SENT_SETTING: &str = "caddy_sent_domain";
const ADMIN_HOME_ONLY_SETTING: &str = "admin_home_only";
/// "on": Caddy writes the access log for GeoMetrikks (GeoMetrikks part 2).
const ACCESS_LOG_SETTING: &str = "caddy_access_log";
/// "off" when the admin switched off the safety headers Caddy adds to
/// Bottleship's own pages (#417); on unless switched off.
const SECURITY_HEADERS_SETTING: &str = "caddy_security_headers";
/// Extra lines inside Bottleship's own address block (Setup C, task 4).
const OWN_EXTRA_SETTING: &str = "caddy_own_extra";
/// The most bytes of extra lines.
pub const OWN_EXTRA_MAX: usize = 4096;
/// The Cloudflare tunnel's address (#421): empty or missing while off.
const TUNNEL_SETTING: &str = "caddy_tunnel_peer";
/// "own": the addresses Bottleship writes for Caddy use a certificate Caddy
/// makes itself (#632). Behind a tunnel nothing from the internet reaches
/// Caddy, so it can't get a public one; visitors see Cloudflare's.
const CERTIFICATE_SETTING: &str = "caddy_certificate";
/// How many different addresses the tunnel tally holds (#421).
const TUNNEL_TALLY_HELD: usize = 8;
/// How long a tunnel visit stays in the tally: a day.
pub const TUNNEL_TALLY_SECONDS: i64 = 24 * 60 * 60;

/// Where things are, from the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaddyPaths {
    /// Bottleship's folder, as Bottleship sees it (`BOTTLESHIP_CADDY_DIR`, default
    /// `/etc/caddy/bottleship`). Mount it at the same path in both containers, so
    /// the import line Bottleship shows is right for Caddy too.
    pub folder: PathBuf,
    /// The owner's Caddyfile (`BOTTLESHIP_CADDYFILE`, default
    /// `/etc/caddy/Caddyfile`).
    pub caddyfile: PathBuf,
    /// Bottleship may change the Caddyfile ([`edit`];
    /// `BOTTLESHIP_CADDYFILE_EDIT`, on unless it says `off`).
    pub edit: bool,
    /// Caddy's admin API (`BOTTLESHIP_CADDY_ADMIN`, default
    /// `http://localhost:2019`).
    pub admin: AdminAddress,
    /// Where Caddy reaches Bottleship (`BOTTLESHIP_CADDY_UPSTREAM`, default
    /// `localhost:<port>`). In a shared container network, `bottleship:8585`.
    pub upstream: String,
    /// The access log Caddy writes for GeoMetrikks when it is switched on
    /// (`BOTTLESHIP_CADDY_ACCESS_LOG`, a path inside Caddy's container;
    /// [`access_log_path_ok`]). Never typed on a page.
    pub access_log: String,
}

impl Default for CaddyPaths {
    fn default() -> Self {
        Self {
            folder: PathBuf::from(crate::config::DEFAULT_CADDY_DIR),
            caddyfile: PathBuf::from(crate::config::DEFAULT_CADDYFILE),
            edit: true,
            admin: AdminAddress::Tcp {
                host: "localhost".to_string(),
                port: 2019,
            },
            upstream: format!("localhost:{}", crate::config::DEFAULT_PORT),
            access_log: crate::config::DEFAULT_CADDY_ACCESS_LOG.to_string(),
        }
    }
}

impl CaddyPaths {
    /// The one line the owner adds to their Caddyfile.
    pub fn import_line(&self) -> String {
        format!("import {}", self.import_pattern())
    }

    /// What the import line imports: `/etc/caddy/bottleship/*.caddy`.
    pub fn import_pattern(&self) -> String {
        format!("{}/*.caddy", self.folder.display())
    }

    fn snippet_path(&self) -> PathBuf {
        self.folder.join(SNIPPET_FILE)
    }
}

/// Is `upstream` a plain `host:port` that is safe to write into a Caddyfile?
pub fn is_plain_upstream(upstream: &str) -> bool {
    let Some((host, port)) = upstream.rsplit_once(':') else {
        return false;
    };
    !host.is_empty()
        && port.parse::<u16>().is_ok_and(|port| port != 0)
        && host.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'[' | b']' | b':')
        })
}

/// Why a domain was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainRefused {
    /// Not a web address (see [`AddressRefused`]).
    NotAName(AddressRefused),
    /// A home-network name (`bottleship.lan`): Caddy can't get a certificate for
    /// it, and nobody outside could reach it.
    HomeName,
    /// A subdomain (an uploaded website or an app) already has this address;
    /// it would hide Bottleship.
    WebsiteHasIt,
    /// Bottleship is online. Changing the domain now would lock everyone out
    /// until Caddy is sent the new one, so it must go back home first.
    WhileOnline,
}

/// Checks the domain typed on the Caddy screen. Forgiving about how it is
/// typed (`https://Example.com/` becomes `example.com`).
pub fn check_domain(typed: &str) -> Result<String, DomainRefused> {
    let domain = check_address(typed, None).map_err(DomainRefused::NotAName)?;
    if crate::net::is_local_name(&domain, &[]) {
        return Err(DomainRefused::HomeName);
    }
    Ok(domain)
}

/// Checks Bottleship's own web address, typed on the Caddy screen. The same
/// as [`check_domain`], except that a name that only works at home
/// (`bottleship.home`) is allowed: the owner may serve it with Caddy's own
/// certificates and a home DNS (Pi-hole), and never put it on the internet.
/// The screen warns when it saves one ([`crate::net::is_local_name`]). The
/// app blocks Bottleship writes follow this rule too, so an app under a home
/// name still gets its block (#530). Hosted websites and other sites' domains
/// keep [`check_domain`]'s rule.
pub fn check_own_domain(typed: &str) -> Result<String, DomainRefused> {
    check_address(typed, None).map_err(DomainRefused::NotAName)
}

/// Whether `path` may be Caddy's access log: under `/var/log/`, only
/// letters, digits and `._-` between single `/`, no `.` or `..` part, ending
/// in `.log`, at most 200 bytes. It goes into Caddy's settings as it is, so
/// nothing else may.
pub fn access_log_path_ok(path: &str) -> bool {
    path.len() <= 200
        && path.starts_with("/var/log/")
        && path.ends_with(".log")
        && path.split('/').skip(1).all(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        })
}

/// The owner's choices that change the snippet: the access log for
/// GeoMetrikks (its path when on), the safety headers (#417) and the
/// Cloudflare tunnel's address (#421).
#[derive(Debug, Clone, Copy)]
pub struct SnippetChoices<'a> {
    pub access_log: Option<&'a str>,
    pub security_headers: bool,
    /// The address a Cloudflare tunnel (cloudflared) reaches Caddy from:
    /// visits from it, and only from it, are told the visitor's address from
    /// Cloudflare's `CF-Connecting-IP`.
    pub tunnel_peer: Option<std::net::IpAddr>,
    /// Lines the owner added for Bottleship's own address, already checked
    /// by [`check_own_extra`] (empty: none).
    pub own_extra: &'a str,
    /// Caddy makes these addresses' certificates itself (#632).
    pub own_certificate: bool,
}

/// Why extra lines for Bottleship's own address were not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtraRefused {
    TooLong,
    /// A control character other than a tab or a line break.
    Control,
    /// A line naming one of the `X-Bottleship-` headers, which Bottleship
    /// trusts only from its own block.
    BottleshipHeader,
    /// Braces or quotes that don't close, or text that would end Bottleship's
    /// block and start another place. The line, counted from 1, when known.
    Shape(Option<usize>),
}

/// Checks lines meant for the inside of Bottleship's own address block, and
/// returns them with plain line endings and no blank end. They are put in
/// the block word for word, so they must stay inside it: the block is read
/// with Caddy's own rules for text ([`layout`]) and has to come out as that
/// one site, followed by the one more site put after it, nothing else.
pub fn check_own_extra(text: &str) -> Result<String, ExtraRefused> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim_matches(|c: char| c == '\n' || c == ' ' || c == '\t');
    if text.len() > OWN_EXTRA_MAX {
        return Err(ExtraRefused::TooLong);
    }
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(ExtraRefused::Control);
    }
    if text.to_ascii_lowercase().contains("x-bottleship-") {
        return Err(ExtraRefused::BottleshipHeader);
    }
    if text.is_empty() {
        return Ok(String::new());
    }
    // A second block after it: lines that don't close swallow it, and lines
    // that close the first block early leave a stray `}` or a third site.
    let wrapped = format!("bottleship.test {{\n{text}\n}}\nafter.test {{\n}}\n");
    match layout::sites(&wrapped) {
        Ok(sites)
            if sites.len() == 2
                && sites[0].address == "bottleship.test"
                && sites[1].address == "after.test" =>
        {
            Ok(text.to_string())
        }
        Ok(_) => Err(ExtraRefused::Shape(None)),
        // The wrapper adds one line before the text.
        Err(layout::NotUnderstood { line }) => Err(ExtraRefused::Shape(
            Some(line.saturating_sub(1)).filter(|at| *at > 0),
        )),
    }
}

/// The placeholder Bottleship's `map` fills with the visitor's address (#421).
pub const TUNNEL_VISITOR: &str = "{bottleship_visitor}";

/// The `map` that works out the visitor's address behind a Cloudflare tunnel
/// (#421), checked against Caddy 2.11. Caddy matches the connection's own
/// address (`{remote_host}`, never a header) joined to `CF-Connecting-IP`:
/// from the tunnel's address, a header that looks like one address is used;
/// anything else (another sender, no header, two headers, a list, junk) keeps
/// Caddy's `{client_ip}`, as without a tunnel. `indent` is the tabs before
/// each line.
fn tunnel_map(peer: Option<std::net::IpAddr>, indent: &str) -> String {
    let mut text = format!(
        "{indent}map \"{{remote_host}}|{{header.CF-Connecting-IP}}\" {TUNNEL_VISITOR} {{\n"
    );
    if let Some(peer) = peer {
        // An address's text is digits, hex letters, dots and colons: only the
        // dots mean something in a pattern.
        let peer = peer.to_canonical().to_string().replace('.', "\\.");
        text.push_str(&format!(
            "{indent}\t~^{peer}\\|(\\d+\\.\\d+\\.\\d+\\.\\d+|[0-9A-Fa-f:]*:[0-9A-Fa-f:.]*)$ \"${{1}}\"\n"
        ));
    }
    text.push_str(&format!("{indent}\tdefault {{client_ip}}\n{indent}}}\n"));
    text
}

/// The text of Bottleship's snippet: readable Caddyfile, explained in comments.
///
/// `domain` and `websites` are already-checked names (letters, digits, dots,
/// hyphens), `upstream` a checked `host:port`, `key` hexadecimal; nothing
/// here can break out of its place in the file.
pub fn snippet(
    domain: &str,
    hub_sites: &[String],
    websites: &[String],
    apps: &[GatedApp],
    upstream: &str,
    key: &str,
    choices: SnippetChoices<'_>,
) -> String {
    let SnippetChoices {
        access_log,
        security_headers,
        tunnel_peer,
        own_extra,
        own_certificate,
    } = choices;
    let mut text = String::new();
    text.push_str(
        "# Written by Bottleship (the website in a bottle). Bottleship replaces this file whenever its\n\
         # Caddy settings are sent again, so changes made here will not last.\n\
         #\n\
         # To stop using Bottleship with Caddy, remove Bottleship's import line from your\n\
         # Caddyfile, and any `import bottleship_gate` lines, then reload Caddy.\n\
         #\n\
         # Each block sends visitors to Bottleship, adding three lines Bottleship relies on:\n\
         # a key that proves the visitor came through this Caddy, their real\n\
         # address, and whether they used https. Keep the key private.\n",
    );
    // Behind a Cloudflare tunnel (#421), the visitor's address comes from
    // Bottleship's `map`, which each block that sends it imports.
    let (visitor, tunnel) = match tunnel_peer {
        Some(_) => (TUNNEL_VISITOR, "\timport bottleship_tunnel\n"),
        None => ("{client_ip}", ""),
    };
    let proof = format!(
        "\t\theader_up X-Bottleship-Proxy-Key \"{key}\"\n\
         \t\theader_up X-Bottleship-Proxy caddy\n\
         \t\theader_up X-Bottleship-Client-Ip {visitor}\n\
         \t\theader_up X-Bottleship-Scheme {{scheme}}\n"
    );
    text.push_str(&format!(
        "\n# The visitor's address behind a Cloudflare tunnel (Bottleship's Proxy page).\n\
         # Only visits from the tunnel's own address{peer} may name the visitor, in\n\
         # Cloudflare's CF-Connecting-IP; everyone else is Caddy's {{client_ip}}. In your\n\
         # own blocks, `import bottleship_tunnel` and use {TUNNEL_VISITOR}.\n\
         (bottleship_tunnel) {{\n{map}}}\n",
        peer = match tunnel_peer {
            Some(peer) => format!(" ({})", peer.to_canonical()),
            None => " (none set: off)".to_string(),
        },
        map = tunnel_map(tunnel_peer, "\t"),
    ));
    // The login gate. Any site block can use it with `import bottleship_gate`,
    // including the owner's own. While Bottleship is stopped or says no, the
    // app stays shut (the gate fails closed).
    text.push_str(&format!(
        "\n# Bottleship's login gate. Put `import bottleship_gate` inside an app's block, and\n\
         # Caddy asks Bottleship before letting each visit through. A visitor's own\n\
         # X-Bottleship-User (and its signature) is removed first: only Bottleship's answer\n\
         # may set them. Bottleship\n\
         # answers {pass} itself (where a signed-in visitor gets this app's\n\
         # own pass), and the pass is removed before the visit reaches the app.\n\
         # `invoke` makes Caddy ask before any `handle` or `route` of the block,\n\
         # wherever the import line stands.\n\
         &(bottleship_gate) {{\n\
         \troute {{\n\
         {gate_tunnel}\
         \t\trequest_header -X-Bottleship-User\n\
         \t\trequest_header -X-Bottleship-User-Signature\n\
         \t\treverse_proxy {pass} {upstream} {{\n\
         {proof}\
         \t\t}}\n\
         \t\tforward_auth {upstream} {{\n\
         \t\turi {gate}\n\
         {proof}\
         \t\tcopy_headers X-Bottleship-User X-Bottleship-User-Signature\n\
         \t\t}}\n\
         \t\trequest_header Cookie \"{cookie}=[^;]*;?\\s*\" \"\"\n\
         \t}}\n\
         }}\n\
         (bottleship_gate) {{\n\
         \tinvoke bottleship_gate\n\
         }}\n",
        gate = crate::web::gate::GATE_CHECK_PATH,
        gate_tunnel = if tunnel_peer.is_some() {
            "\t\timport bottleship_tunnel\n"
        } else {
            ""
        },
        pass = crate::web::gate::PASS_PATH,
        cookie = crate::web::gate::APP_PASS_COOKIE,
    ));
    // When an app doesn't answer (Caddy's 502, 503 or 504), visitors get a
    // friendly "Back soon" page in Bottleship's look instead of Caddy's bare
    // error. The page stands alone, so it shows even while Bottleship is stopped.
    text.push_str(&format!(
        "\n# Bottleship's \"back soon\" page for an app that isn't answering. Put\n\
         # `import bottleship_down` inside an app's block to use it.\n\
         (bottleship_down) {{\n\
         \thandle_errors {{\n\
         \t\t@bottleship_down expression {{err.status_code}} in [502, 503, 504]\n\
         \t\thandle @bottleship_down {{\n\
         \t\t\theader Content-Type \"text/html; charset=utf-8\"\n\
         \t\t\theader Cache-Control \"no-store\"\n\
         \t\t\theader Retry-After \"30\"\n\
         \t\t\trespond `{page}` 503\n\
         \t\t}}\n\
         \t}}\n\
         }}\n",
        page = crate::maintenance::down_page_html(crate::maintenance::DownPage::App),
    ));
    // The same for Bottleship's own address and the websites it hosts, when
    // Bottleship itself isn't answering: "The ship is down".
    text.push_str(&format!(
        "\n# Bottleship's \"ship is down\" page, for its own address and its websites while\n\
         # Bottleship isn't answering.\n\
         (bottleship_ship_down) {{\n\
         \thandle_errors {{\n\
         \t\t@bottleship_ship_down expression {{err.status_code}} in [502, 503, 504]\n\
         \t\thandle @bottleship_ship_down {{\n\
         \t\t\theader Content-Type \"text/html; charset=utf-8\"\n\
         \t\t\theader Cache-Control \"no-store\"\n\
         \t\t\theader Retry-After \"30\"\n\
         \t\t\trespond `{page}` 503\n\
         \t\t}}\n\
         \t}}\n\
         }}\n",
        page = crate::maintenance::down_page_html(crate::maintenance::DownPage::Ship),
    ));
    // The access log for GeoMetrikks (switched on on the Proxy page). Always
    // there, empty while it is off, so an owner's own `import bottleship_log`
    // never breaks Caddy. What could hold a secret is never written: the
    // query is cut from every address (invite codes, one-time passes,
    // `?apikey=`), every header is dropped (keys, cookies, a Referer with a
    // code in it), and Bottleship's own `/.bottleship/` calls are skipped.
    match access_log.filter(|path| access_log_path_ok(path)) {
        Some(path) => text.push_str(&format!(
            "\n# The access log for GeoMetrikks (switched on on Bottleship's Proxy page). It\n\
             # keeps visitors' addresses, never a page's query or any header. Put\n\
             # `import bottleship_log` in your own sites' blocks to log them too.\n\
             (bottleship_log) {{\n\
             \t@bottleship_unlogged path /.bottleship/* /heartbeat/* /hooks/git/* /hooks/stack/* /metrics\n\
             \tlog_skip @bottleship_unlogged\n\
             \tlog {{\n\
             \t\toutput file {path} {{\n\
             \t\t\troll_size 10MiB\n\
             \t\t\troll_keep 3\n\
             \t\t\tmode 0644\n\
             \t\t}}\n\
             \t\tformat filter {{\n\
             \t\t\twrap json\n\
             \t\t\trequest>uri regexp \\?.* \"\"\n\
             \t\t\trequest>headers delete\n\
             \t\t\tresp_headers delete\n\
             \t\t}}\n\
             \t}}\n\
             }}\n"
        )),
        None => text.push_str(
            "\n# The access log for GeoMetrikks is off (Bottleship's Proxy page); while it is,\n\
             # `import bottleship_log` does nothing.\n\
             (bottleship_log) {\n}\n",
        ),
    }
    // Safety rules for visitors' browsers on Bottleship's own pages (#417),
    // sent by Caddy as Bottleship can't know it is reached over https. Not
    // on the websites Bottleship hosts or on apps, which may embed things
    // these would break. HSTS without includeSubDomains or preload: other
    // apps on subdomains may not all be on https, and it is hard to undo.
    // `?` sets each only where Bottleship's answer hasn't already.
    let safety = if security_headers {
        "\theader {\n\
         \t\t?Strict-Transport-Security \"max-age=31536000\"\n\
         \t\t?Permissions-Policy \"camera=(), microphone=(), geolocation=(), payment=(), usb=()\"\n\
         \t\t?Cross-Origin-Opener-Policy \"same-origin\"\n\
         \t\t?Cross-Origin-Resource-Policy \"same-origin\"\n\
         \t}\n"
    } else {
        ""
    };
    let certificate = if own_certificate {
        "\t# Behind the tunnel, Caddy makes this certificate itself.\n\ttls internal\n"
    } else {
        ""
    };
    let block = |text: &mut String, comment: &str, name: &str, safety: &str, extra: &str| {
        // The owner's own choice of certificate wins.
        let certificate = if names_a_certificate(extra) {
            ""
        } else {
            certificate
        };
        // The owner's lines come first, word for word (not indented: a line
        // may be inside quoted text).
        let extra = if extra.is_empty() {
            String::new()
        } else {
            format!("\t# Added on Bottleship's Proxy page.\n{extra}\n")
        };
        text.push_str(&format!(
            "\n# {comment}\n{name} {{\n\
             {extra}\
             {certificate}\
             \timport bottleship_log\n\
             \timport bottleship_ship_down\n\
             {tunnel}\
             {safety}\
             \treverse_proxy {upstream} {{\n\
             {proof}\
             \t}}\n}}\n"
        ));
    };
    block(&mut text, "Bottleship itself", domain, safety, own_extra);
    for site in hub_sites {
        block(
            &mut text,
            "Another site of this Bottleship",
            site,
            safety,
            "",
        );
    }
    for website in websites {
        block(&mut text, "A subdomain Bottleship hosts", website, "", "");
    }
    for app in apps {
        text.push_str(&format!(
            "\n# An app behind Bottleship's sign-in: {}\n{} {{\n\
             {certificate}\
             \timport bottleship_log\n\
             \timport bottleship_gate\n\
             \timport bottleship_down\n\
             \treverse_proxy {}\n}}\n",
            app.comment_name, app.address, app.upstream
        ));
    }
    text
}

/// Whether lines for a site already say which certificate it uses.
fn names_a_certificate(lines: &str) -> bool {
    lines
        .lines()
        .any(|line| line.split_whitespace().next() == Some("tls"))
}

/// Whether a Caddyfile gets every certificate without a visit from the
/// internet already: from a DNS challenge.
fn certificates_by_dns(caddyfile: &str) -> bool {
    caddyfile
        .lines()
        .any(|line| line.split_whitespace().next() == Some("acme_dns"))
}

/// An app whose whole block Bottleship writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatedApp {
    /// The app's name, made safe for a comment line.
    pub comment_name: String,
    pub address: String,
    pub upstream: String,
}

/// The apps Bottleship writes blocks for: those with a checked address and
/// upstream. (Apps whose block is in the owner's Caddyfile only need the
/// `import bottleship_gate` line there.)
fn gated_apps(db: &Connection) -> rusqlite::Result<Vec<GatedApp>> {
    let rows = db
        .prepare("SELECT name, address, upstream FROM apps WHERE upstream != '' ORDER BY address")?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter(|(_, address, upstream)| {
            // The same rule as Bottleship's own address: under a home-only
            // name (`bottleship.home`) the apps get their blocks too (#530).
            check_own_domain(address).as_deref() == Ok(address.as_str())
                && is_plain_upstream(upstream)
                && !crate::fetch::upstream_is_protected(upstream)
        })
        .map(|(name, address, upstream)| GatedApp {
            comment_name: name.chars().filter(|c| !c.is_control()).collect(),
            address,
            upstream,
        })
        .collect())
}

/// The Caddy settings stored in Bottleship's database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaddySettings {
    /// The domain Bottleship lives at, once chosen.
    pub domain: Option<String>,
    /// Caddy accepted Bottleship's snippet for this exact domain.
    pub sent: bool,
}

/// What the gate needs on every request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GateSettings {
    pub domain: Option<String>,
    pub proxy_key: Option<String>,
    /// Online, Bottleship's admin pages open only from the home network or VPN
    /// (f71). Only switched on while [`HomeTrust::Trusted`].
    pub admin_home_only: bool,
    /// Whether home addresses reported by the proxy may be believed.
    pub home_trust: HomeTrust,
    /// The key before "Make a new key", still accepted until the time given
    /// (seconds since 1970), so Caddy's reload can't lock anyone out.
    pub previous_key: Option<(String, i64)>,
    /// The owner said a proxy (Cloudflare, say) stands before Caddy on
    /// purpose: such visits still never count as home, but aren't warned
    /// about.
    pub front_proxy_expected: bool,
}

/// What happened when the admin pressed "Send to Caddy".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendOutcome {
    /// Caddy reloaded with Bottleship's snippet.
    Sent,
    /// Bottleship's file is written and Caddy checked it, but Caddy wasn't asked
    /// to reload: the owner restarts Caddy (for plugins that can't reload).
    WrittenRestartNeeded,
    /// No domain chosen yet.
    NoDomain,
    /// The Caddyfile couldn't be read. Holds the reason.
    CaddyfileUnreadable(String),
    /// The Caddyfile doesn't have Bottleship's import line, so Caddy would never
    /// see the snippet.
    NoImportLine,
    /// The owner's Caddyfile has a site at Bottleship's address already, which
    /// Caddy would refuse. Holds where it sends visitors. Nothing was sent.
    AddressTaken(String),
    /// The snippet couldn't be written. Holds the reason. Nothing changed.
    CouldNotWrite(String),
    /// Caddy couldn't be reached, or refused. The old file is back; Caddy
    /// is running exactly as before.
    Caddy(AdminError),
    /// Caddy refused, and putting the old file back failed too. Caddy is
    /// still running the old settings, but the file on disk is Bottleship's new
    /// one. Holds both reasons.
    CaddyAndPutBack(AdminError, String),
    /// An app's upstream reaches Caddy's admin address or one of this
    /// machine's protected ports (by name or by what it resolves to now).
    /// Holds the app's name. Nothing was sent.
    UpstreamProtected(String),
}

/// What the Caddy screen shows about the server right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    /// The Caddyfile as read, or why it couldn't be.
    pub caddyfile: Result<Reading, String>,
    /// Caddy's admin API answered.
    pub reachable: Result<(), AdminError>,
    /// The snippet file currently in the folder, if any.
    pub snippet: Option<String>,
    /// Bottleship's file differs from what Bottleship would write now (a website or
    /// app was added or changed since it was last sent).
    pub out_of_date: bool,
}

impl fmt::Display for SendOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

/// Bottleship's side of Caddy.
/// Who asked for a change, for the activity log: an admin, or (`None`) the
/// `bottleship` command on the server itself.
#[derive(Clone)]
struct Asker(Option<(AdminSession, std::net::IpAddr)>);

impl Asker {
    fn admin(who: &TwoStepAdminSession, from: std::net::IpAddr) -> Self {
        Self(Some((who.as_admin(), from)))
    }

    fn record(
        &self,
        db: &Connection,
        now: i64,
        event: Event,
        subject: &str,
        change: Option<(&str, &str)>,
    ) -> rusqlite::Result<()> {
        match &self.0 {
            Some((who, from)) => record_admin_change(db, now, who, event, subject, change, *from),
            None => record_system_change(db, now, event, subject, change.unwrap_or_default(), None),
        }
    }
}

#[derive(Clone)]
pub struct Caddy {
    db: Db,
    paths: Arc<CaddyPaths>,
    /// One send at a time, so two admins can't interleave writes and
    /// put-backs.
    sending: Arc<Mutex<()>>,
    /// When (seconds since 1970) a request last arrived with Bottleship's key
    /// while Bottleship was still in home-network mode: proof that Caddy passes
    /// visitors on, shown on the screen before going online. 0 for never.
    seen: Arc<std::sync::atomic::AtomicI64>,
    /// The last visitor addresses seen through the proxy (see
    /// [`home_trust`]).
    recent: Arc<std::sync::Mutex<home_trust::RecentVisits>>,
    /// The last addresses that came straight to the port, for noticing a
    /// container network that hides visitors (#497).
    direct: Arc<std::sync::Mutex<home_trust::DirectVisits>>,
    /// Requests that tried to get around Caddy, counted since the last
    /// write (see [`edge`]).
    edge: Arc<std::sync::Mutex<edge::Counted>>,
    /// Visits that came through a Cloudflare tunnel, by the address Caddy
    /// gave them: visits and last time (#421).
    tunnel_tally: Arc<std::sync::Mutex<std::collections::HashMap<std::net::IpAddr, (i64, i64)>>>,
    /// Where Caddy last connected from ([`Self::tunnel_address_shared`]).
    seen_at: Arc<std::sync::Mutex<Option<std::net::IpAddr>>>,
    /// The self-test's one-time request, waiting to arrive (step 28).
    probe: Arc<std::sync::Mutex<self_test::Probe>>,
    /// One self-test run at a time.
    testing: Arc<Mutex<()>>,
    /// Where Caddy's visits last came from: Caddy's own address, as a
    /// suggestion for the Pi-hole records (step 28).
    caddy_peer: Arc<std::sync::Mutex<Option<std::net::IpAddr>>>,
    /// One "Make a new key" at a time, so a put-back can't undo another's key.
    keying: Arc<Mutex<()>>,
    /// A change to the Caddyfile waiting for the owner's yes ([`edit`]).
    draft: Arc<Mutex<Option<edit::Draft>>>,
    /// The running self-test's own marker, so its requests aren't taken for
    /// visitors (step 28).
    pub(crate) self_test_marker: Arc<std::sync::Mutex<Option<String>>>,
    /// The look at Bottleship's address from outside ([`outside`]).
    outside: outside::Looking,
}

impl Caddy {
    pub fn new(db: Db, paths: CaddyPaths) -> Self {
        Self {
            db,
            paths: Arc::new(paths),
            sending: Arc::new(Mutex::new(())),
            seen: Arc::new(std::sync::atomic::AtomicI64::new(0)),
            recent: Arc::default(),
            direct: Arc::default(),
            edge: Arc::default(),
            tunnel_tally: Arc::default(),
            seen_at: Arc::default(),
            probe: Arc::default(),
            testing: Arc::new(Mutex::new(())),
            caddy_peer: Arc::default(),
            keying: Arc::new(Mutex::new(())),
            draft: Arc::default(),
            self_test_marker: Arc::default(),
            outside: outside::Looking::default(),
        }
    }

    /// Notes that Caddy just passed a visitor to Bottleship.
    pub fn saw_caddy(&self, now: i64) {
        self.seen.store(now, std::sync::atomic::Ordering::Relaxed);
    }

    /// When Caddy last passed a visitor to Bottleship, if since Bottleship started.
    pub fn last_seen(&self) -> Option<i64> {
        let at = self.seen.load(std::sync::atomic::Ordering::Relaxed);
        (at > 0).then_some(at)
    }

    pub fn paths(&self) -> &CaddyPaths {
        &self.paths
    }

    async fn run<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let result = work(&transaction)?;
                transaction.commit()?;
                Ok(result)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Like `run`, on a read-only connection that runs alongside other
    /// reads and writes (issue #12). For work that changes nothing.
    async fn read<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db.read(work).await.map_err(AuthError::Db)
    }

    pub async fn settings(&self) -> Result<CaddySettings, AuthError> {
        self.read(|db| {
            let domain = read(db, DOMAIN_SETTING)?;
            let sent = read(db, SENT_SETTING)?;
            Ok(CaddySettings {
                sent: domain.is_some() && sent == domain,
                domain,
            })
        })
        .await
    }

    /// The domain and the proxy key, for the gate.
    pub async fn gate_settings(&self) -> Result<GateSettings, AuthError> {
        self.read(|db| {
            Ok(GateSettings {
                domain: read(db, DOMAIN_SETTING)?,
                proxy_key: read(db, KEY_SETTING)?,
                admin_home_only: read(db, ADMIN_HOME_ONLY_SETTING)?.as_deref() == Some("1"),
                home_trust: read(db, "home_trust")?
                    .map(|stored| HomeTrust::from_stored(&stored))
                    .unwrap_or_default(),
                previous_key: match (
                    read(db, PREVIOUS_KEY_SETTING)?,
                    read(db, PREVIOUS_KEY_UNTIL_SETTING)?.and_then(|until| until.parse().ok()),
                ) {
                    (Some(key), Some(until)) => Some((key, until)),
                    _ => None,
                },
                front_proxy_expected: read(db, FRONT_PROXY_SETTING)?.as_deref() == Some("1"),
            })
        })
        .await
    }

    /// The key Bottleship's snippet makes Caddy send, made the first time it is
    /// needed and kept from then on, so Caddy's copy stays valid. `None` if
    /// the computer's random number source isn't available.
    pub async fn proxy_key(&self) -> Result<Option<String>, AuthError> {
        self.run(|db| {
            if let Some(key) = read(db, KEY_SETTING)? {
                return Ok(Some(key));
            }
            let Some(key) = new_key() else {
                return Ok(None);
            };
            write(db, KEY_SETTING, &key)?;
            Ok(Some(key))
        })
        .await
    }

    /// Settings to copy for nginx and Traefik (they hold the key: show them
    /// only to an admin who signed in with two-factor).
    pub async fn other_proxy_settings(
        &self,
        _who: &TwoStepAdminSession,
    ) -> Result<Option<(String, String)>, AuthError> {
        // nginx and Traefik users never send to Caddy, which is where the
        // key is otherwise first made.
        if self.proxy_key().await?.is_none() {
            return Ok(None);
        }
        let upstream = self.paths.upstream.clone();
        self.run(move |db| other_proxy_texts(db, &upstream)).await
    }

    /// Strict account limits (#498, 2026-12-09): sign-ins from home are
    /// counted like any others. Off unless the Admin turned it on.
    pub async fn strict_account_limits(&self) -> Result<bool, AuthError> {
        self.read(|db| Ok(read(db, crate::auth::STRICT_SETTING)?.as_deref() == Some("1")))
            .await
    }

    /// Turns strict account limits on or off. Logged as a setting change.
    pub async fn set_strict_account_limits(
        &self,
        who: &TwoStepAdminSession,
        on: bool,
        from: std::net::IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let who = who.as_admin();
        self.run(move |db| {
            let setting = crate::auth::STRICT_SETTING;
            let before = read(db, setting)?.as_deref() == Some("1");
            if before != on {
                write(db, setting, if on { "1" } else { "0" })?;
                let words = |on: bool| if on { "strict" } else { "higher from home" };
                record_admin_change(
                    db,
                    now,
                    &who,
                    Event::SettingChanged,
                    setting,
                    Some((words(before), words(on))),
                    from,
                )?;
            }
            Ok(())
        })
        .await
    }

    /// Online, keep Bottleship's admin pages to the home network or VPN (f71).
    /// Logged as a setting change. `Ok(false)`: refused, because switching
    /// it on needs the outside check to have passed (see [`home_trust`]).
    pub async fn set_admin_home_only(
        &self,
        who: &TwoStepAdminSession,
        on: bool,
        from: std::net::IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let who = who.as_admin();
        self.run(move |db| {
            let trust = read(db, "home_trust")?
                .map(|stored| HomeTrust::from_stored(&stored))
                .unwrap_or_default();
            if on && !matches!(trust, HomeTrust::Trusted { .. }) {
                return Ok(false);
            }
            let before = read(db, ADMIN_HOME_ONLY_SETTING)?.as_deref() == Some("1");
            if before != on {
                write(db, ADMIN_HOME_ONLY_SETTING, if on { "1" } else { "0" })?;
                let words = |on: bool| if on { "home network only" } else { "anywhere" };
                record_admin_change(
                    db,
                    now,
                    &who,
                    Event::SettingChanged,
                    ADMIN_HOME_ONLY_SETTING,
                    Some((words(before), words(on))),
                    from,
                )?;
            }
            Ok(true)
        })
        .await
    }

    /// Chooses the domain. Changing it means sending to Caddy again before
    /// going online.
    pub async fn set_domain(
        &self,
        who: &TwoStepAdminSession,
        typed: &str,
        from: std::net::IpAddr,
        now: i64,
    ) -> Result<Result<String, DomainRefused>, AuthError> {
        self.save_domain(Asker::admin(who, from), typed, None, now)
            .await
    }

    /// [`Caddy::set_domain`] after the admin agreed to it: if the only thing
    /// in the way is an app entry at exactly this address (Settings → Pages →
    /// Subdomains), that entry is removed and the domain becomes Bottleship's.
    /// An uploaded website or a site's domain in the way is still refused. The
    /// app the entry pointed to is not touched.
    pub async fn set_domain_taking_over(
        &self,
        who: &TwoStepAdminSession,
        typed: &str,
        entry: i64,
        from: std::net::IpAddr,
        now: i64,
    ) -> Result<Result<String, DomainRefused>, AuthError> {
        self.save_domain(Asker::admin(who, from), typed, Some(entry), now)
            .await
    }

    async fn save_domain(
        &self,
        who: Asker,
        typed: &str,
        take_over: Option<i64>,
        now: i64,
    ) -> Result<Result<String, DomainRefused>, AuthError> {
        let domain = match check_own_domain(typed) {
            Ok(domain) => domain,
            Err(refused) => return Ok(Err(refused)),
        };
        self.run(move |db| {
            let before = read(db, DOMAIN_SETTING)?.unwrap_or_default();
            if before == domain {
                return Ok(Ok(domain));
            }
            // Written by `Auth`; only the exact word means online.
            if read(db, "exposure")?.as_deref() == Some("online") {
                return Ok(Err(DomainRefused::WhileOnline));
            }
            let saving = crate::addresses::Saving::BottleshipDomain;
            if let Some(used) = crate::addresses::in_use(db, &domain, saving)? {
                // Only the app entry the admin was shown may be taken over, and
                // only when asked to.
                let shown = crate::hub_site::app_entry_at(db, &domain)?
                    .filter(|found| Some(found.id) == take_over);
                match shown {
                    Some(found) if used == crate::addresses::InUse::App => {
                        crate::apps::delete_row(db, found.id)?;
                        who.record(db, now, Event::AppDeleted, &domain, None)?;
                    }
                    _ => return Ok(Err(DomainRefused::WebsiteHasIt)),
                }
            }
            {
                write(db, DOMAIN_SETTING, &domain)?;
                write(db, SENT_SETTING, "")?;
                let change = Some((before.as_str(), domain.as_str()));
                who.record(db, now, Event::SettingChanged, DOMAIN_SETTING, change)?;
            }
            Ok(Ok(domain))
        })
        .await
    }

    /// The domain, chosen by a command on the server itself: only for those,
    /// which ask for no proof. Not while visitors are on it.
    pub(crate) async fn set_domain_from_server_shell(
        &self,
        typed: &str,
        now: i64,
    ) -> Result<Result<String, DomainRefused>, AuthError> {
        let online = self
            .read(|db| Ok(read(db, "exposure")?.as_deref() == Some("online")))
            .await?;
        if online {
            return Ok(Err(DomainRefused::WhileOnline));
        }
        self.save_domain(Asker(None), typed, None, now).await
    }

    /// `bottleship caddy-connect` (#513): the domain, sent to Caddy, from the
    /// server itself. Asks for no proof, because anyone who can run commands
    /// there already controls Bottleship. It goes online only from the page.
    pub async fn connect_from_server_shell(
        &self,
        typed: &str,
        front_proxy: bool,
        now: i64,
    ) -> Result<Result<SendOutcome, DomainRefused>, AuthError> {
        // Saving the domain it already has is fine on the page, but nothing
        // is sent from here while visitors are on it.
        if let Err(refused) = self.set_domain_from_server_shell(typed, now).await? {
            return Ok(Err(refused));
        }
        if front_proxy {
            self.save_front_proxy_expected(Asker(None), true, now)
                .await?;
        }
        self.write_snippet(&Asker(None), now, true, Asked::default())
            .await
            .map(Ok)
    }

    /// Reads the Caddyfile, asks Caddy if it's there, and reads Bottleship's
    /// current snippet, for the screen.
    pub async fn look(&self) -> Look {
        let paths = Arc::clone(&self.paths);
        let caddyfile = read_caddyfile(&paths.caddyfile)
            .await
            .map(|text| caddyfile::read(&text));
        let reachable = admin::ping(&paths.admin).await;
        let snippet = tokio::fs::read_to_string(paths.snippet_path()).await.ok();
        let paths_for_look = Arc::clone(&paths);
        let wanted = self
            .run(move |db| wanted_snippet(db, &paths_for_look))
            .await
            .ok()
            .flatten();
        let out_of_date = matches!((&snippet, &wanted), (Some(now), Some(wanted)) if now != wanted);
        Look {
            caddyfile,
            reachable,
            snippet,
            out_of_date,
        }
    }

    /// Writes Bottleship's snippet and asks Caddy to reload. If Caddy refuses, the
    /// old file is put back (or the new one removed, if there was none), so
    /// what is on disk matches what Caddy is running.
    pub async fn send(
        &self,
        who: &TwoStepAdminSession,
        from: std::net::IpAddr,
        now: i64,
    ) -> Result<SendOutcome, AuthError> {
        self.write_snippet(&Asker::admin(who, from), now, true, Asked::default())
            .await
    }

    /// Like [`Caddy::send`], but Caddy only checks the new settings (without
    /// loading them) and the owner restarts Caddy. For Caddy builds with a
    /// plugin that can't reload (caddy-security's local user file). If
    /// Caddy finds a problem, or can't be asked, the old file is put back,
    /// so the next restart can't fail because of Bottleship.
    pub async fn write_only(
        &self,
        who: &TwoStepAdminSession,
        from: std::net::IpAddr,
        now: i64,
    ) -> Result<SendOutcome, AuthError> {
        self.write_snippet(&Asker::admin(who, from), now, false, Asked::default())
            .await
    }

    /// Whether Caddy writes the access log for GeoMetrikks.
    pub async fn access_log_on(&self) -> Result<bool, AuthError> {
        self.run(|db| Ok(read(db, ACCESS_LOG_SETTING)?.as_deref() == Some("on")))
            .await
    }

    /// Switches the access log for GeoMetrikks on or off, sending to Caddy at
    /// once (or, with `reload` false, writing for a restart). It stays as
    /// asked only if Caddy took it; otherwise it goes back, and the outcome
    /// says Caddy's own words (a folder Caddy can't write, say).
    pub async fn set_access_log(
        &self,
        who: &TwoStepAdminSession,
        on: bool,
        from: std::net::IpAddr,
        now: i64,
        reload: bool,
    ) -> Result<SendOutcome, AuthError> {
        self.write_snippet(
            &Asker::admin(who, from),
            now,
            reload,
            Asked {
                log: Some(on),
                ..Asked::default()
            },
        )
        .await
    }

    /// Whether Caddy adds the safety headers to Bottleship's own pages (#417).
    pub async fn security_headers_on(&self) -> Result<bool, AuthError> {
        self.run(security_headers_from).await
    }

    /// Switches the safety headers on or off, like [`Self::set_access_log`]:
    /// sent to Caddy at once (or written for a restart), and kept as asked
    /// only if Caddy took it.
    pub async fn set_security_headers(
        &self,
        who: &TwoStepAdminSession,
        on: bool,
        from: std::net::IpAddr,
        now: i64,
        reload: bool,
    ) -> Result<SendOutcome, AuthError> {
        self.write_snippet(
            &Asker::admin(who, from),
            now,
            reload,
            Asked {
                headers: Some(on),
                ..Asked::default()
            },
        )
        .await
    }

    /// The Cloudflare tunnel's address, while Bottleship takes visitors'
    /// addresses from it (#421).
    pub async fn tunnel_peer(&self) -> Result<Option<std::net::IpAddr>, AuthError> {
        self.run(tunnel_peer_from).await
    }

    /// Takes visitors' addresses from a Cloudflare tunnel at `peer`, or
    /// stops (`None`), like [`Self::set_security_headers`]: sent to Caddy at
    /// once (or written for a restart), and kept only if Caddy took it. The
    /// caller has checked that `peer` is on the home network.
    pub async fn set_tunnel_peer(
        &self,
        who: &TwoStepAdminSession,
        peer: Option<std::net::IpAddr>,
        from: std::net::IpAddr,
        now: i64,
        reload: bool,
    ) -> Result<SendOutcome, AuthError> {
        let asked = Asked {
            tunnel: Some(peer.map(|peer| peer.to_canonical())),
            ..Asked::default()
        };
        self.write_snippet(&Asker::admin(who, from), now, reload, asked)
            .await
    }

    /// Has Caddy make the certificates of Bottleship's addresses itself, or
    /// get public ones again (#632), and sends to Caddy at once. Kept only if
    /// Caddy took it. A Caddyfile that gets certificates from a DNS challenge
    /// needs no certificate of its own, so there it is sent without.
    pub async fn set_own_certificate(
        &self,
        who: &TwoStepAdminSession,
        on: bool,
        from: std::net::IpAddr,
        now: i64,
    ) -> Result<SendOutcome, AuthError> {
        let by_dns = on
            && read_caddyfile(&self.paths.caddyfile)
                .await
                .is_ok_and(|text| certificates_by_dns(&text));
        let asked = Asked {
            certificate: Some(on && !by_dns),
            ..Asked::default()
        };
        self.write_snippet(&Asker::admin(who, from), now, true, asked)
            .await
    }

    /// The extra lines for Bottleship's own address (empty: none).
    pub async fn own_extra(&self) -> Result<String, AuthError> {
        self.run(|db| Ok(read(db, OWN_EXTRA_SETTING)?.unwrap_or_default()))
            .await
    }

    /// Puts `text` inside Bottleship's own address block, or takes the lines
    /// away (empty), like [`Self::set_security_headers`]: sent to Caddy at
    /// once (or written for a restart), and kept only if Caddy took it. A
    /// text that isn't safe to put there is refused before Caddy is asked.
    pub async fn set_own_extra(
        &self,
        who: &TwoStepAdminSession,
        text: &str,
        from: std::net::IpAddr,
        now: i64,
        reload: bool,
    ) -> Result<Result<SendOutcome, ExtraRefused>, AuthError> {
        let checked = match check_own_extra(text) {
            Ok(checked) => checked,
            Err(refused) => return Ok(Err(refused)),
        };
        let asked = Asked {
            extra: Some(checked),
            ..Asked::default()
        };
        self.write_snippet(&Asker::admin(who, from), now, reload, asked)
            .await
            .map(Ok)
    }

    /// Counts a visit through Caddy that carried `CF-Connecting-IP` while
    /// Caddy reported a home address for it (#421): a Cloudflare tunnel at
    /// that address, whose visitors all share it. Memory only, a few
    /// addresses, so a flood can't grow it.
    pub fn note_tunnel_visit(&self, address: std::net::IpAddr, now: i64) {
        let Ok(mut tally) = self.tunnel_tally.lock() else {
            return;
        };
        tally.retain(|_, (_, last)| now - *last < TUNNEL_TALLY_SECONDS);
        let address = address.to_canonical();
        let held = tally.len();
        match tally.get_mut(&address) {
            Some((count, last)) => {
                *count = count.saturating_add(1);
                *last = now;
            }
            None if held < TUNNEL_TALLY_HELD => {
                tally.insert(address, (1, now));
            }
            None => {}
        }
    }

    /// The newest of them: its address, and when.
    fn last_tunnel_visit(&self) -> Option<(std::net::IpAddr, i64)> {
        let tally = self.tunnel_tally.lock().ok()?;
        tally
            .iter()
            .map(|(address, (_, last))| (*address, *last))
            .max_by_key(|(_, last)| *last)
    }

    /// The tunnel visits counted in the last day (#421): address, visits,
    /// newest first.
    pub fn tunnel_tally(&self, now: i64) -> Vec<(std::net::IpAddr, i64)> {
        let Ok(tally) = self.tunnel_tally.lock() else {
            return Vec::new();
        };
        let mut seen: Vec<(std::net::IpAddr, i64, i64)> = tally
            .iter()
            .filter(|(_, (_, last))| now - *last < TUNNEL_TALLY_SECONDS)
            .map(|(address, (count, last))| (*address, *count, *last))
            .collect();
        seen.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
        seen.into_iter()
            .map(|(address, count, _)| (address, count))
            .collect()
    }

    /// "Make a new key" (step 28): a new key goes into Caddy's settings, and
    /// the old one keeps working for a while, so Caddy's reload (or, with
    /// `reload` false, the owner's restart) can't lock anyone out: 2 minutes
    /// after a reload, an hour when the owner restarts Caddy by hand. If
    /// Caddy refuses the new settings, the old key is put back as it was.
    pub async fn make_new_key(
        &self,
        who: &TwoStepAdminSession,
        from: std::net::IpAddr,
        now: i64,
        reload: bool,
    ) -> Result<SendOutcome, AuthError> {
        let Some(new) = new_key() else {
            return Ok(SendOutcome::CouldNotWrite(
                "the computer's random number source is not available".to_string(),
            ));
        };
        let _one_at_a_time = self.keying.lock().await;
        let grace = if reload {
            NEW_KEY_GRACE_RELOAD
        } else {
            NEW_KEY_GRACE_RESTART
        };
        let admin = who.as_admin();
        let before = self
            .run(move |db| {
                let before = swap_key(db, &new, now + grace)?;
                record_admin_change(
                    db,
                    now,
                    &admin,
                    Event::SettingChanged,
                    KEY_SETTING,
                    None,
                    from,
                )?;
                Ok(before)
            })
            .await?;
        let outcome = self
            .write_snippet(&Asker::admin(who, from), now, reload, Asked::default())
            .await;
        let worked = matches!(
            outcome,
            Ok(SendOutcome::Sent | SendOutcome::WrittenRestartNeeded)
        );
        if !worked {
            // Caddy still has the old key: so must Bottleship (also when
            // something failed before Caddy was asked).
            self.run(move |db| key_as_before(db, &before)).await?;
        }
        let outcome = outcome?;
        Ok(outcome)
    }

    /// Forgets the old key once its time is up (run each minute).
    pub async fn forget_old_key(&self, now: i64) -> Result<(), AuthError> {
        self.run(move |db| {
            let until: Option<i64> =
                read(db, PREVIOUS_KEY_UNTIL_SETTING)?.and_then(|until| until.parse().ok());
            if until.is_some_and(|until| until < now) {
                clear(db, &[PREVIOUS_KEY_SETTING, PREVIOUS_KEY_UNTIL_SETTING])?;
            }
            Ok(())
        })
        .await
    }

    /// With `log` set, the access log as asked instead of as saved: the
    /// setting is written only once Caddy took it, inside the same lock, so
    /// no other send ever carries an access log Caddy hasn't accepted.
    async fn write_snippet(
        &self,
        who: &Asker,
        now: i64,
        reload: bool,
        asked: Asked,
    ) -> Result<SendOutcome, AuthError> {
        let Asked {
            log,
            headers,
            tunnel,
            extra,
            certificate,
        } = asked.clone();
        let _one_at_a_time = self.sending.lock().await;
        let paths = Arc::clone(&self.paths);

        if self.proxy_key().await?.is_none() {
            return Ok(SendOutcome::CouldNotWrite(
                "the computer's random number source is not available".to_string(),
            ));
        }
        // Judged again on what each name resolves to now, so an app can't
        // be pointed at Caddy's own control address through a name.
        let upstreams: Vec<(String, String)> = self
            .run(|db| {
                db.prepare("SELECT name, upstream FROM apps WHERE upstream != '' ORDER BY address")?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await?;
        for (name, upstream) in upstreams {
            if crate::fetch::upstream_reaches_protected(&upstream).await {
                return Ok(SendOutcome::UpstreamProtected(name));
            }
        }
        let wanted_paths = Arc::clone(&paths);
        let (domain, text, sites) = self
            .run(move |db| {
                let domain = read(db, DOMAIN_SETTING)?;
                let text = wanted_snippet_with(db, &wanted_paths, asked)?;
                // The sites the snippet holds, as `snippet_with` picks them.
                let sites: Vec<String> = hub_site_domains(db)?
                    .into_iter()
                    .filter(|site| domain.as_deref() != Some(site.as_str()))
                    .collect();
                Ok((domain, text, sites))
            })
            .await?;
        let (Some(domain), Some(text)) = (domain, text) else {
            return Ok(SendOutcome::NoDomain);
        };

        let caddyfile_text = match read_caddyfile(&paths.caddyfile).await {
            Ok(text) => text,
            Err(reason) => return Ok(SendOutcome::CaddyfileUnreadable(reason)),
        };
        let reading = caddyfile::read(&caddyfile_text);
        if !reading.imports_exactly(&paths.import_pattern()) {
            return Ok(SendOutcome::NoImportLine);
        }
        if let Some(site) = reading.site_at(&domain) {
            let goes_to = site.sends_to.join(" ");
            return Ok(SendOutcome::AddressTaken(if goes_to.is_empty() {
                domain
            } else {
                format!("{domain} → {goes_to}")
            }));
        }

        let path = paths.snippet_path();
        let old = match tokio::fs::read_to_string(&path).await {
            Ok(old) => Some(old),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Ok(SendOutcome::CouldNotWrite(error.to_string())),
        };
        if let Err(error) = write_file(&paths.folder, &path, &text).await {
            return Ok(SendOutcome::CouldNotWrite(error));
        }

        let asked = if reload {
            admin::load_caddyfile(&paths.admin, &caddyfile_text).await
        } else {
            admin::check_caddyfile(&paths.admin, &caddyfile_text).await
        };
        if let Err(refused) = asked {
            let put_back = match &old {
                Some(old) => write_file(&paths.folder, &path, old).await,
                None => tokio::fs::remove_file(&path)
                    .await
                    .map_err(|error| error.to_string()),
            };
            return Ok(match put_back {
                Ok(()) => SendOutcome::Caddy(refused),
                Err(problem) => {
                    // The new file stays on disk: leave a trace (S2 of the
                    // review of #225).
                    let who = who.clone();
                    let left = domain.clone();
                    self.run(move |db| who.record(db, now, Event::CaddyFileLeft, &left, None))
                        .await?;
                    SendOutcome::CaddyAndPutBack(refused, problem)
                }
            });
        }

        let who = who.clone();
        if let Some(on) = log {
            let wanted = if on { "on" } else { "" };
            let changer = who.clone();
            self.run(move |db| {
                let before = read(db, ACCESS_LOG_SETTING)?.unwrap_or_default();
                if before != wanted {
                    write(db, ACCESS_LOG_SETTING, wanted)?;
                    changer.record(
                        db,
                        now,
                        Event::SettingChanged,
                        ACCESS_LOG_SETTING,
                        Some((before.as_str(), wanted)),
                    )?;
                }
                Ok(())
            })
            .await?;
        }
        if let Some(on) = headers {
            let wanted = if on { "" } else { "off" };
            let changer = who.clone();
            self.run(move |db| {
                let before = read(db, SECURITY_HEADERS_SETTING)?.unwrap_or_default();
                if before != wanted {
                    write(db, SECURITY_HEADERS_SETTING, wanted)?;
                    changer.record(
                        db,
                        now,
                        Event::SettingChanged,
                        SECURITY_HEADERS_SETTING,
                        Some((before.as_str(), wanted)),
                    )?;
                }
                Ok(())
            })
            .await?;
        }
        if let Some(peer) = tunnel {
            let wanted = peer
                .map(|peer| peer.to_canonical().to_string())
                .unwrap_or_default();
            let changer = who.clone();
            self.run(move |db| {
                let before = read(db, TUNNEL_SETTING)?.unwrap_or_default();
                if before != wanted {
                    write(db, TUNNEL_SETTING, &wanted)?;
                    changer.record(
                        db,
                        now,
                        Event::SettingChanged,
                        TUNNEL_SETTING,
                        Some((before.as_str(), wanted.as_str())),
                    )?;
                }
                Ok(())
            })
            .await?;
        }
        if let Some(own) = certificate {
            let wanted = if own { "own" } else { "" };
            let changer = who.clone();
            self.run(move |db| {
                let before = read(db, CERTIFICATE_SETTING)?.unwrap_or_default();
                if before != wanted {
                    write(db, CERTIFICATE_SETTING, wanted)?;
                    changer.record(
                        db,
                        now,
                        Event::SettingChanged,
                        CERTIFICATE_SETTING,
                        Some((before.as_str(), wanted)),
                    )?;
                }
                Ok(())
            })
            .await?;
        }
        if let Some(wanted) = extra {
            let changer = who.clone();
            self.run(move |db| {
                let before = read(db, OWN_EXTRA_SETTING)?.unwrap_or_default();
                if before != wanted {
                    write(db, OWN_EXTRA_SETTING, &wanted)?;
                    // Only that it changed: the lines may hold a token, so
                    // neither the old nor the new text goes in the list.
                    changer.record(db, now, Event::SettingChanged, OWN_EXTRA_SETTING, None)?;
                }
                Ok(())
            })
            .await?;
        }
        if !reload {
            // Not "sent": Caddy runs the old settings until it restarts.
            // Going online waits until a visit arrives through Caddy with
            // the key (as for nginx and Traefik).
            self.run(move |db| who.record(db, now, Event::CaddyWritten, &domain, None))
                .await?;
            return Ok(SendOutcome::WrittenRestartNeeded);
        }
        self.run(move |db| {
            write(db, SENT_SETTING, &domain)?;
            // Each site that was in the file is known to be served (#579).
            for site in &sites {
                crate::hub_site::note_served(db, site)?;
            }
            who.record(db, now, Event::CaddySent, &domain, None)
        })
        .await?;
        Ok(SendOutcome::Sent)
    }
}

/// Caddy's words for a plugin that can't reload while Caddy runs. Seen with
/// caddy-security's local user file (2026-11-13): Caddy's own
/// `systemctl reload caddy` fails the same way.
pub fn cannot_reload_at_all(detail: &str) -> bool {
    detail.contains("already belongs to a security runtime")
}

/// The snippet as shown on the page: the key is replaced, so it never
/// appears on a screen someone could photograph or a page a browser keeps.
pub fn hide_key(snippet: &str) -> String {
    snippet
        .lines()
        .map(|line| {
            if line
                .trim_start()
                .starts_with("header_up X-Bottleship-Proxy-Key")
            {
                let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
                format!("{indent}header_up X-Bottleship-Proxy-Key \"(hidden)\"")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The key, the one before it, and until when that one counts.
pub(crate) type KeyBefore = (Option<String>, Option<String>, Option<String>);

/// Puts a new key in use; the old one still counts until then.
pub(crate) fn swap_key(db: &Connection, new: &str, until: i64) -> rusqlite::Result<KeyBefore> {
    let old = read(db, KEY_SETTING)?;
    let before = (
        old.clone(),
        read(db, PREVIOUS_KEY_SETTING)?,
        read(db, PREVIOUS_KEY_UNTIL_SETTING)?,
    );
    write(db, KEY_SETTING, new)?;
    match &old {
        Some(old) => {
            write(db, PREVIOUS_KEY_SETTING, old)?;
            write(db, PREVIOUS_KEY_UNTIL_SETTING, &until.to_string())?;
        }
        None => clear(db, &[PREVIOUS_KEY_SETTING, PREVIOUS_KEY_UNTIL_SETTING])?,
    }
    Ok(before)
}

pub(crate) fn key_as_before(db: &Connection, before: &KeyBefore) -> rusqlite::Result<()> {
    let (old, previous, until) = before;
    for (name, value) in [
        (KEY_SETTING, old),
        (PREVIOUS_KEY_SETTING, previous),
        (PREVIOUS_KEY_UNTIL_SETTING, until),
    ] {
        match value {
            Some(value) => write(db, name, value)?,
            None => clear(db, &[name])?,
        }
    }
    Ok(())
}

/// The names Bottleship answers for through its proxy, and the apps behind
/// its sign-in, for a proxy other than Caddy.
pub(crate) struct ProxyNames {
    pub domain: String,
    /// Its other sites, and the websites it hosts.
    pub websites: Vec<String>,
    pub apps: Vec<GatedApp>,
}

/// `None` until a domain is chosen.
pub(crate) fn proxy_names(db: &Connection) -> rusqlite::Result<Option<ProxyNames>> {
    let Some(domain) = read(db, DOMAIN_SETTING)? else {
        return Ok(None);
    };
    let mut websites = hub_site_domains(db)?;
    websites.extend(public_websites(db)?);
    let mut had = std::collections::HashSet::from([domain.clone()]);
    websites.retain(|site| had.insert(site.clone()));
    let mut apps = gated_apps(db)?;
    apps.retain(|app| had.insert(app.address.clone()));
    Ok(Some(ProxyNames {
        domain,
        websites,
        apps,
    }))
}

/// Copy-ready settings for nginx and Traefik, `None` until a domain is
/// chosen and the key made.
fn other_proxy_texts(
    db: &Connection,
    upstream: &str,
) -> rusqlite::Result<Option<(String, String)>> {
    let (Some(domain), Some(key)) = (read(db, DOMAIN_SETTING)?, read(db, KEY_SETTING)?) else {
        return Ok(None);
    };
    let websites: Vec<String> = public_websites(db)?
        .into_iter()
        .filter(|site| *site != domain)
        .collect();
    let apps = gated_apps(db)?;
    let facts = other_proxies::Facts {
        domain: &domain,
        websites: &websites,
        apps: &apps,
        upstream,
        key: &key,
    };
    Ok(Some((
        other_proxies::nginx(&facts),
        other_proxies::traefik(&facts),
    )))
}

/// What Bottleship's file should say now. `None` until a domain is chosen and the
/// key made.
fn wanted_snippet(db: &Connection, paths: &CaddyPaths) -> rusqlite::Result<Option<String>> {
    wanted_snippet_with(db, paths, Asked::default())
}

/// A change to the snippet, asked for and not yet taken by Caddy: each is
/// saved only once Caddy took the settings.
#[derive(Debug, Clone, Default)]
struct Asked {
    log: Option<bool>,
    headers: Option<bool>,
    /// `Some(None)`: the tunnel switched off.
    tunnel: Option<Option<std::net::IpAddr>>,
    /// Checked lines for Bottleship's own address (`Some("")`: none).
    extra: Option<String>,
    /// Caddy makes the certificates itself (#632).
    certificate: Option<bool>,
}

/// [`wanted_snippet`], with the access log as asked (`Some`) instead of as
/// saved.
fn wanted_snippet_with(
    db: &Connection,
    paths: &CaddyPaths,
    asked: Asked,
) -> rusqlite::Result<Option<String>> {
    let Asked {
        log,
        headers,
        tunnel,
        extra,
        certificate,
    } = asked;
    let upstream = paths.upstream.as_str();
    let (Some(domain), Some(key)) = (read(db, DOMAIN_SETTING)?, read(db, KEY_SETTING)?) else {
        return Ok(None);
    };
    let websites: Vec<String> = public_websites(db)?
        .into_iter()
        .filter(|site| *site != domain)
        .collect();
    let hub_sites: Vec<String> = hub_site_domains(db)?
        .into_iter()
        .filter(|site| *site != domain)
        .collect();
    let apps = gated_apps(db)?;
    let on = match log {
        Some(on) => on,
        None => read(db, ACCESS_LOG_SETTING)?.as_deref() == Some("on"),
    };
    let access_log = on.then_some(paths.access_log.as_str());
    let headers = match headers {
        Some(on) => on,
        None => security_headers_from(db)?,
    };
    let tunnel_peer = match tunnel {
        Some(peer) => peer,
        None => tunnel_peer_from(db)?,
    };
    let own_extra = match extra {
        Some(text) => text,
        None => read(db, OWN_EXTRA_SETTING)?.unwrap_or_default(),
    };
    let own_certificate = match certificate {
        Some(own) => own,
        None => own_certificate(db)?,
    };
    Ok(Some(snippet(
        &domain,
        &hub_sites,
        &websites,
        &apps,
        upstream,
        &key,
        SnippetChoices {
            access_log,
            security_headers: headers,
            tunnel_peer,
            own_extra: &own_extra,
            own_certificate,
        },
    )))
}

/// Whether Caddy makes the certificates of Bottleship's addresses itself
/// (#632). The tunnel then has to accept them.
pub fn own_certificate(db: &Connection) -> rusqlite::Result<bool> {
    Ok(read(db, CERTIFICATE_SETTING)?.as_deref() == Some("own"))
}

/// The Cloudflare tunnel's address, when switched on (#421).
fn tunnel_peer_from(db: &Connection) -> rusqlite::Result<Option<std::net::IpAddr>> {
    Ok(read(db, TUNNEL_SETTING)?.and_then(|text| text.parse().ok()))
}

/// Whether Caddy adds the safety headers (#417): on unless switched off.
fn security_headers_from(db: &Connection) -> rusqlite::Result<bool> {
    Ok(read(db, SECURITY_HEADERS_SETTING)?.as_deref() != Some("off"))
}

/// The key before the newest, and until when it still counts (step 28).
pub(crate) const PREVIOUS_KEY_SETTING: &str = "caddy_previous_key";
pub(crate) const PREVIOUS_KEY_UNTIL_SETTING: &str = "caddy_previous_key_until";
/// "A proxy stands before my Caddy on purpose" (step 28).
pub(crate) const FRONT_PROXY_SETTING: &str = "caddy_front_proxy";

pub(crate) fn read(db: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    Ok(db
        .prepare("SELECT value FROM settings WHERE key = ?1")?
        .query_row([key], |row| row.get::<_, String>(0))
        .optional()?
        .filter(|value| !value.is_empty()))
}

/// How long the old key works after "Make a new key": Caddy reloads at once,
/// or the owner restarts it by hand.
pub const NEW_KEY_GRACE_RELOAD: i64 = 2 * 60;
pub const NEW_KEY_GRACE_RESTART: i64 = 60 * 60;

fn clear(db: &Connection, keys: &[&str]) -> rusqlite::Result<()> {
    for key in keys {
        db.execute("DELETE FROM settings WHERE key = ?1", [key])?;
    }
    Ok(())
}

pub(crate) fn write(db: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    db.prepare(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET
             value = excluded.value,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
    )?
    .execute((key, value))?;
    Ok(())
}

/// Bottleship's domain, once chosen (step 43).
pub fn chosen_domain(db: &Connection) -> rusqlite::Result<Option<String>> {
    read(db, DOMAIN_SETTING)
}

/// Every name Caddy is told to serve: Bottleship's domain, websites on
/// their own names and apps behind the gate (step 43's records follow these).
pub fn served_names(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut names: Vec<String> = Vec::new();
    if let Some(domain) = read(db, DOMAIN_SETTING)? {
        names.push(domain);
    }
    names.extend(hub_site_domains(db)?);
    names.extend(public_websites(db)?);
    // An app under a home name gets its block (#530) but is never a name
    // to publish: it only works at home.
    names.extend(
        gated_apps(db)?
            .into_iter()
            .map(|app| app.address)
            .filter(|address| !crate::net::is_local_name(address, &[])),
    );
    let mut seen = std::collections::BTreeSet::new();
    names.retain(|name| seen.insert(name.to_ascii_lowercase()));
    Ok(names
        .into_iter()
        .map(|name| name.to_ascii_lowercase())
        .collect())
}

/// The domains of the hub's other sites (step 48d), each checked again
/// before going into Caddy. The main site's domain is [`DOMAIN_SETTING`].
fn hub_site_domains(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let domains = db
        .prepare(
            "SELECT domain FROM hub_sites WHERE id != ?1 AND domain != '' ORDER BY position, id",
        )?
        .query_map([crate::hub_site::HubSiteId::MAIN], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(domains
        .into_iter()
        .filter(|domain| check_domain(domain).as_deref() == Ok(domain.as_str()))
        .collect())
}

/// Hosted websites with an address the internet can reach (not `.lan`,
/// `.localhost` and so on), each checked again before going into Caddy.
fn public_websites(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let addresses = db
        .prepare("SELECT address FROM sites ORDER BY address")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(addresses
        .into_iter()
        .filter(|address| check_domain(address).as_deref() == Ok(address.as_str()))
        .collect())
}

/// 32 random bytes, as hexadecimal.
pub(crate) fn new_key() -> Option<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).ok()?;
    Some(crate::auth::hex(&bytes))
}

async fn read_caddyfile(path: &Path) -> Result<String, String> {
    use tokio::io::AsyncReadExt;
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let mut text = String::new();
    // One byte more than allowed is read, to tell a file of exactly the
    // limit from a longer one. A longer one is refused rather than cut
    // short: Caddy would be sent half a Caddyfile.
    file.take(MAX_CADDYFILE_BYTES + 1)
        .read_to_string(&mut text)
        .await
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if text.len() as u64 > MAX_CADDYFILE_BYTES {
        return Err(format!(
            "{}: longer than {} MB, which Bottleship does not read",
            path.display(),
            MAX_CADDYFILE_BYTES / (1024 * 1024)
        ));
    }
    Ok(text)
}

/// Writes a file whole or not at all: to a hidden temporary file first
/// (which `*.caddy` doesn't match), then renamed over the old one.
pub(crate) async fn write_file(folder: &Path, path: &Path, text: &str) -> Result<(), String> {
    let folder = folder.to_path_buf();
    let path = path.to_path_buf();
    let text = text.to_string();
    tokio::task::spawn_blocking(move || {
        // A dot in front and an ending of its own: neither Caddy nor
        // Traefik reads it.
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let temporary = folder.join([".", &name, ".new"].concat());
        let result = (|| {
            // It holds the proxy key (#142): written where only Bottleship
            // can read it, as a new file, then given the old file's mode
            // (an admin who made it 640 for Caddy's group keeps that), or
            // the usual 644 so a Caddy running as its own user can read it.
            let _ = std::fs::remove_file(&temporary);
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(&temporary)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(&path)
                    .map(|old| old.permissions().mode() & 0o777)
                    .unwrap_or(0o644);
                std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(mode))?;
            }
            std::fs::rename(&temporary, &path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result.map_err(|error| format!("{}: {error}", path.display()))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn domains_are_tidied_and_home_names_refused() {
        assert_eq!(
            check_domain(" https://Example.COM/ "),
            Ok("example.com".into())
        );
        assert_eq!(
            check_domain("lab.example.org."),
            Ok("lab.example.org".into())
        );
        assert_eq!(check_domain("bottleship.lan"), Err(DomainRefused::HomeName));
        // Bottleship's own address may be a home name, but still has to be a name.
        assert_eq!(
            check_own_domain(" Bottleship.HOME "),
            Ok("bottleship.home".to_string())
        );
        assert_eq!(
            check_own_domain("box.localhost"),
            Ok("box.localhost".to_string())
        );
        assert!(matches!(
            check_own_domain("192.168.1.5"),
            Err(DomainRefused::NotAName(_))
        ));
        assert!(matches!(
            check_own_domain("bottleship"),
            Err(DomainRefused::NotAName(_))
        ));
        assert_eq!(check_domain("box.localhost"), Err(DomainRefused::HomeName));
        assert!(matches!(
            check_domain("192.168.1.5"),
            Err(DomainRefused::NotAName(_))
        ));
        assert!(matches!(
            check_domain("example.com {"),
            Err(DomainRefused::NotAName(_))
        ));
        assert!(matches!(
            check_domain("a\nb.com"),
            Err(DomainRefused::NotAName(_))
        ));
        assert!(matches!(check_domain(""), Err(DomainRefused::NotAName(_))));
    }

    #[test]
    fn the_access_log_for_geometrikks_keeps_no_query_header_or_own_calls() {
        let app = GatedApp {
            comment_name: "Jellyfin".into(),
            address: "tv.example.com".into(),
            upstream: "localhost:8096".into(),
        };
        let sites = ["orchard.example".to_string()];
        let websites = ["blog.example.com".to_string()];
        let apps = [app];
        // Off: an empty snippet, so an owner's own import still works.
        let off = snippet(
            "example.com",
            &sites,
            &websites,
            &apps,
            "localhost:8585",
            "k",
            SnippetChoices {
                access_log: None,
                security_headers: true,
                tunnel_peer: None,
                own_extra: "",
                own_certificate: false,
            },
        );
        assert!(off.contains("(bottleship_log) {\n}\n"), "{off}");
        assert!(!off.contains("output file"));
        // On: every block Bottleship writes logs, through the filter.
        let on = snippet(
            "example.com",
            &sites,
            &websites,
            &apps,
            "localhost:8585",
            "k",
            SnippetChoices {
                access_log: Some("/var/log/caddy/bottleship-access.log"),
                security_headers: true,
                tunnel_peer: None,
                own_extra: "",
                own_certificate: false,
            },
        );
        let log = &on[on.find("(bottleship_log) {").unwrap()..];
        let log = &log[..log.find("\n}\n").unwrap()];
        for needed in [
            "@bottleship_unlogged path /.bottleship/* /heartbeat/* /hooks/git/* /hooks/stack/* /metrics",
            "log_skip @bottleship_unlogged",
            "mode 0644",
            "output file /var/log/caddy/bottleship-access.log {",
            "roll_keep 3",
            "wrap json",
            "request>uri regexp \\?.* \"\"",
            "request>headers delete",
            "resp_headers delete",
        ] {
            assert!(log.contains(needed), "{needed}: {log}");
        }
        assert_eq!(
            on.matches("\timport bottleship_log\n").count(),
            4,
            "own, hub, website, app"
        );
        // For checking with a real Caddy (`caddy validate`) by hand.
        if let Ok(out) = std::env::var("BOTTLESHIP_SNIPPET_OUT") {
            let _ = std::fs::write(out, &on);
        }
        // A path that isn't one is never written, whatever asks.
        for bad in [
            "/etc/passwd",
            "/var/log/x.log\n}\nevil {",
            "/var/log/../etc/cron.d/x.log",
            "/var/log/a b.log",
        ] {
            assert!(!access_log_path_ok(bad), "{bad:?}");
            let text = snippet(
                "example.com",
                &[],
                &[],
                &[],
                "localhost:8585",
                "k",
                SnippetChoices {
                    access_log: Some(bad),
                    security_headers: true,
                    tunnel_peer: None,
                    own_extra: "",
                    own_certificate: false,
                },
            );
            assert!(!text.contains("output file"), "{bad:?}");
        }
        assert!(access_log_path_ok("/var/log/caddy/bottleship-access.log"));
    }

    #[test]
    fn safety_headers_go_on_bottleships_own_blocks_only_and_can_be_off() {
        let block_of = |text: &str, name: &str| -> String {
            let start = text.find(&format!("\n{name} {{\n")).unwrap();
            let rest = &text[start + 1..];
            rest[..rest.find("\n}\n").unwrap()].to_string()
        };
        let apps = [GatedApp {
            comment_name: "TV".into(),
            address: "tv.example.com".into(),
            upstream: "localhost:8096".into(),
        }];
        let make = |on: bool| {
            snippet(
                "example.com",
                &["other.example.net".to_string()],
                &["blog.example.com".to_string()],
                &apps,
                "localhost:8585",
                "k",
                SnippetChoices {
                    access_log: None,
                    security_headers: on,
                    tunnel_peer: None,
                    own_extra: "",
                    own_certificate: false,
                },
            )
        };
        let on = make(true);
        for name in ["example.com", "other.example.net"] {
            let block = block_of(&on, name);
            for line in [
                "?Strict-Transport-Security \"max-age=31536000\"",
                "?Permissions-Policy \"camera=(), microphone=(), geolocation=(), payment=(), usb=()\"",
                "?Cross-Origin-Opener-Policy \"same-origin\"",
                "?Cross-Origin-Resource-Policy \"same-origin\"",
            ] {
                assert!(block.contains(line), "{name}: {line}\n{block}");
            }
            // Never the hard-to-undo kinds of HSTS.
            assert!(!block.contains("includeSubDomains") && !block.contains("preload"));
        }
        for name in ["blog.example.com", "tv.example.com"] {
            assert!(!block_of(&on, name).contains("header {"), "{name}");
        }
        let off = make(false);
        assert!(!off.contains("Strict-Transport-Security"), "{off}");
        assert!(!off.contains("Permissions-Policy"));
    }

    #[test]
    fn an_old_app_on_caddys_admin_port_is_left_out_of_the_snippet() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        for (name, address, upstream) in [
            ("Admin", "admin.example.com", "localhost:2019"),
            ("TV", "tv.example.com", "localhost:8096"),
        ] {
            db.execute(
                "INSERT INTO apps (name, address, upstream, created_at) VALUES (?1, ?2, ?3, 1)",
                (name, address, upstream),
            )
            .unwrap();
        }
        let apps: Vec<String> = gated_apps(&db)
            .unwrap()
            .into_iter()
            .map(|app| app.address)
            .collect();
        assert_eq!(apps, ["tv.example.com"]);
    }

    #[test]
    fn an_app_under_a_home_name_gets_its_block_but_is_never_published_and_bad_addresses_stay_out() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        for (name, address, upstream) in [
            ("Sonarr", "sonarr.bottleship.home", "localhost:8989"),
            ("TV", "tv.example.com", "localhost:8096"),
            ("Router", "192.168.1.5", "localhost:8080"),
            ("Odd", "evil.example {", "localhost:8081"),
            ("Admin", "admin.bottleship.home", "localhost:2019"),
        ] {
            db.execute(
                "INSERT INTO apps (name, address, upstream, created_at) VALUES (?1, ?2, ?3, 1)",
                (name, address, upstream),
            )
            .unwrap();
        }
        let apps: Vec<String> = gated_apps(&db)
            .unwrap()
            .into_iter()
            .map(|app| app.address)
            .collect();
        // The home name is written. A bare address, a name that could add
        // Caddy lines, and Caddy's own admin port are still left out.
        assert_eq!(apps, ["sonarr.bottleship.home", "tv.example.com"]);
        // Only the public one is a name to publish (Cloudflare's list).
        assert_eq!(served_names(&db).unwrap(), ["tv.example.com"]);
    }

    #[test]
    fn only_plain_upstreams_are_written() {
        for good in [
            "localhost:8585",
            "bottleship:8585",
            "127.0.0.1:8585",
            "[::1]:8585",
        ] {
            assert!(is_plain_upstream(good), "{good}");
        }
        for bad in [
            "localhost",
            "bottleship:0",
            "a b:80",
            "x:80 {",
            "http://x:80",
            ":80",
        ] {
            assert!(!is_plain_upstream(bad), "{bad}");
        }
    }

    #[test]
    fn a_tunnel_names_the_visitor_only_from_its_own_address() {
        let apps = [GatedApp {
            comment_name: "TV".into(),
            address: "tv.example.com".into(),
            upstream: "localhost:8096".into(),
        }];
        let make = |peer: Option<&str>| {
            snippet(
                "example.com",
                &["other.example.net".to_string()],
                &["blog.example.com".to_string()],
                &apps,
                "localhost:8585",
                "k",
                SnippetChoices {
                    access_log: None,
                    security_headers: true,
                    tunnel_peer: peer.map(|peer| peer.parse().unwrap()),
                    own_extra: "",
                    own_certificate: false,
                },
            )
        };
        let off = make(None);
        // Off: the visitor is Caddy's own, as before, and the snippet is
        // there for owners' own blocks, saying only that.
        assert!(!off.contains("\timport bottleship_tunnel\n"), "{off}");
        assert!(!off.contains("Client-Ip {bottleship_visitor}"));
        assert!(off.contains(
            "(bottleship_tunnel) {\n\tmap \"{remote_host}|{header.CF-Connecting-IP}\" {bottleship_visitor} {\n\t\tdefault {client_ip}\n\t}\n}\n"
        ), "{off}");

        let on = make(Some("127.0.0.1"));
        assert!(on.contains(
            "\t\t~^127\\.0\\.0\\.1\\|(\\d+\\.\\d+\\.\\d+\\.\\d+|[0-9A-Fa-f:]*:[0-9A-Fa-f:.]*)$ \"${1}\"\n\t\tdefault {client_ip}\n"
        ), "{on}");
        // Every line that tells Bottleship the visitor uses the map, and every
        // place that sends one imports it: Bottleship's blocks and the gate.
        assert!(!on.contains("Client-Ip {client_ip}"), "{on}");
        assert_eq!(on.matches("Client-Ip {bottleship_visitor}").count(), 5);
        assert_eq!(on.matches("\timport bottleship_tunnel\n").count(), 4);
        assert!(on.contains("\troute {\n\t\timport bottleship_tunnel\n"));
        // The app's own block only sends the visit on to the app.
        let app = &on[on.find("\ntv.example.com {").unwrap()..];
        assert!(!app[..app.find("\n}\n").unwrap()].contains("bottleship_tunnel"));

        let six = make(Some("::ffff:192.168.1.71"));
        assert!(
            six.contains("~^192\\.168\\.1\\.71\\|"),
            "mapped IPv4 is written as IPv4"
        );
        let six = make(Some("fd00::71"));
        assert!(six.contains("~^fd00::71\\|"));
    }

    #[test]
    fn the_snippet_is_readable_and_has_one_block_per_name() {
        let text = snippet(
            "example.com",
            &["orchard.example".to_string()],
            &["blog.example.com".to_string()],
            &[GatedApp {
                comment_name: "Jellyfin".into(),
                address: "tv.example.com".into(),
                upstream: "localhost:8096".into(),
            }],
            "localhost:8585",
            "abc123",
            // The layout without the safety headers; those have their own
            // test below.
            SnippetChoices {
                access_log: None,
                security_headers: false,
                tunnel_peer: None,
                own_extra: "",
                own_certificate: false,
            },
        );
        assert!(text.starts_with("# Written by Bottleship"));
        assert!(text.contains(
            "\nexample.com {\n\timport bottleship_log\n\timport bottleship_ship_down\n\treverse_proxy localhost:8585 {\n"
        ));
        assert!(text.contains("(bottleship_ship_down) {"));
        assert!(text.contains("The ship is down"));
        assert!(text.contains("\nblog.example.com {\n"));
        // Another site of the hub gets a block like Bottleship's own (48d).
        assert!(text.contains(
            "# Another site of this Bottleship\norchard.example {\n\timport bottleship_log\n\timport bottleship_ship_down\n\treverse_proxy localhost:8585 {\n"
        ));
        // Bottleship, the other site, the website, and the gate (its pass
        // path and its question).
        assert_eq!(
            text.matches("header_up X-Bottleship-Proxy-Key \"abc123\"")
                .count(),
            5
        );
        assert_eq!(text.matches("Client-Ip {client_ip}").count(), 5);
        assert!(text.contains("\n(bottleship_gate) {\n\tinvoke bottleship_gate\n}\n"));
        // An app that isn't answering shows Bottleship's "back soon" page, which
        // stands alone (it doesn't need Bottleship to be running).
        let down = &text[text.find("(bottleship_down) {").unwrap()..];
        assert!(down.contains("handle_errors {"));
        assert!(down.contains("@bottleship_down expression {err.status_code} in [502, 503, 504]"));
        assert!(down.contains("respond `<!DOCTYPE html>"));
        assert!(
            !down.contains("stylesheet"),
            "it stands alone: Bottleship may be down"
        );
        assert!(down.contains("503\n"));
        assert!(text.contains(
            "\ntv.example.com {\n\timport bottleship_log\n\timport bottleship_gate\n\timport bottleship_down\n\treverse_proxy localhost:8096\n}\n"
        ));
        assert!(
            text.contains("request_header Cookie \"__Host-bottleship_app_pass=[^;]*;?\\s*\" \"\"")
        );
        // A visitor's own X-Bottleship-User goes before Bottleship is asked. Caddy's
        // copy_headers already drops it when Bottleship answers without one
        // (checked 2026-11-13 with Caddy 2.11.9); this is a second guard.
        let gate = &text[text.find("&(bottleship_gate) {").unwrap()..];
        assert!(
            gate.find("request_header -X-Bottleship-User").unwrap()
                < gate.find("forward_auth").unwrap()
        );
        // The pass path goes to Bottleship before the gate is asked (a visitor
        // with no pass yet must be able to get one).
        assert!(
            gate.find("reverse_proxy /.bottleship/pass localhost:8585 {")
                .unwrap()
                < gate.find("forward_auth").unwrap()
        );
        // Braces balance, so the snippet can't swallow the owner's lines.
        assert_eq!(
            text.matches('{').count()
                - text.matches("{client_ip}").count()
                - text.matches("{scheme}").count(),
            text.matches('}').count()
                - text.matches("{client_ip}").count()
                - text.matches("{scheme}").count()
        );
    }

    #[test]
    fn extra_lines_for_the_own_address_are_checked_before_caddy_is_asked() {
        // Matrix's well-known files: braces and quotes inside a handle and a
        // backtick string, a placeholder, and Windows line endings.
        let matrix = "handle /.well-known/matrix/* {\r\n\theader Access-Control-Allow-Origin *\r\n\trespond /.well-known/matrix/server `{\"m.server\": \"matrix.example.com:443\"}` 200\r\n}\r\n\r\n";
        let kept = check_own_extra(matrix).unwrap();
        assert!(!kept.contains('\r') && kept.starts_with("handle ") && kept.ends_with('}'));
        assert_eq!(check_own_extra("  \n\t\n").unwrap(), "");
        assert_eq!(check_own_extra("").unwrap(), "");
        // One line, and a placeholder.
        assert!(check_own_extra("respond /ping \"{http.request.host}\" 200").is_ok());
        // Braces that don't close.
        assert!(matches!(
            check_own_extra("handle /x {\n\trespond 200"),
            Err(ExtraRefused::Shape(_))
        ));
        // Closing Bottleship's block early and opening another place.
        for escape in [
            "respond /x 200\n}\nevil.example.com {\nrespond 200",
            "}\nevil.example.com {",
            "respond \"{\" 200\n}",
        ] {
            assert!(
                matches!(check_own_extra(escape), Err(ExtraRefused::Shape(_))),
                "{escape}"
            );
        }
        // The trusted headers, in any case.
        for header in [
            "header_up X-Bottleship-Proxy caddy",
            "request_header x-bottleship-client-ip 1.2.3.4",
        ] {
            assert_eq!(check_own_extra(header), Err(ExtraRefused::BottleshipHeader));
        }
        assert_eq!(check_own_extra("respond \u{7}"), Err(ExtraRefused::Control));
        assert_eq!(check_own_extra("respond \0"), Err(ExtraRefused::Control));
        assert_eq!(
            check_own_extra(&"#".repeat(OWN_EXTRA_MAX + 1)),
            Err(ExtraRefused::TooLong)
        );
        assert!(check_own_extra(&"#".repeat(OWN_EXTRA_MAX)).is_ok());
    }

    #[test]
    fn extra_lines_go_first_inside_bottleships_own_block_only() {
        let sites = vec!["hub.example.com".to_string()];
        let websites = vec!["blog.example.com".to_string()];
        let make = |own_extra: &str| {
            snippet(
                "example.com",
                &sites,
                &websites,
                &[],
                "localhost:8585",
                "k",
                SnippetChoices {
                    access_log: None,
                    security_headers: true,
                    tunnel_peer: None,
                    own_extra,
                    own_certificate: false,
                },
            )
        };
        let none = make("");
        let extra = "handle /.well-known/matrix/* {\n\trespond `{\"m.server\": \"m.example.com:443\"}` 200\n}";
        let with = make(extra);
        // Nothing wanted gives today's file byte for byte; nothing else changes.
        assert!(!none.contains("Added on Bottleship"));
        assert_eq!(
            with.replace(
                &format!("\t# Added on Bottleship's Proxy page.\n{extra}\n"),
                ""
            ),
            none
        );
        // First inside the block, once, and not in the other blocks.
        assert_eq!(with.matches(extra).count(), 1);
        let own = &with[with.find("\nexample.com {\n").unwrap()..];
        let first_line = own.lines().nth(2).unwrap();
        assert!(first_line.starts_with("\t# Added on Bottleship"), "{own}");
        assert!(own.find(extra) < own.find("import bottleship_log"), "{own}");
        // The result still reads as the same sites.
        let names = |text: &str| {
            layout::sites(text)
                .unwrap()
                .into_iter()
                .map(|site| site.address)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&with), names(&none));
    }

    #[test]
    fn the_import_line_names_the_folder() {
        let paths = CaddyPaths {
            folder: PathBuf::from("/etc/caddy/bottleship"),
            caddyfile: PathBuf::from("/etc/caddy/Caddyfile"),
            edit: false,
            admin: AdminAddress::Unix("/run/caddy/admin.sock".into()),
            upstream: "localhost:8585".into(),
            access_log: crate::config::DEFAULT_CADDY_ACCESS_LOG.into(),
        };
        assert_eq!(paths.import_line(), "import /etc/caddy/bottleship/*.caddy");
        assert_eq!(
            paths.snippet_path(),
            PathBuf::from("/etc/caddy/bottleship/bottleship.caddy")
        );
    }

    #[tokio::test]
    async fn only_public_website_addresses_go_into_caddy() {
        let folder = tempfile::tempdir().unwrap();
        let config = crate::config::Config::with_data_dir(folder.path());
        let db = crate::db::open(&config).await.unwrap();
        let found = db
            .call(|db| {
                for (n, address) in [
                    "blog.example.com",
                    "blog.bottleship.lan",
                    "photos.example.com",
                    "test.localhost",
                ]
                .iter()
                .enumerate()
                {
                    db.execute(
                        "INSERT INTO sites (address, created_at, position) VALUES (?1, 0, ?2)",
                        (address, n as i64),
                    )?;
                }
                public_websites(db)
            })
            .await
            .unwrap();
        assert_eq!(found, vec!["blog.example.com", "photos.example.com"]);
    }

    #[test]
    fn the_key_is_never_shown() {
        let text = snippet(
            "example.com",
            &[],
            &[],
            &[],
            "localhost:8585",
            "s3cret",
            SnippetChoices {
                access_log: None,
                security_headers: true,
                tunnel_peer: None,
                own_extra: "",
                own_certificate: false,
            },
        );
        let shown = hide_key(&text);
        assert!(!shown.contains("s3cret"));
        assert!(shown.contains("header_up X-Bottleship-Proxy-Key \"(hidden)\""));
    }

    #[test]
    fn keys_are_long_and_different() {
        let (a, b) = (new_key().unwrap(), new_key().unwrap());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        assert!(a.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn behind_a_tunnel_caddy_makes_its_own_certificates_unless_told_otherwise() {
        let app = GatedApp {
            comment_name: "TV".into(),
            address: "tv.example.com".into(),
            upstream: "localhost:8096".into(),
        };
        let text = |own_certificate, own_extra| {
            snippet(
                "example.com",
                &["orchard.example".to_string()],
                &["blog.example.com".to_string()],
                std::slice::from_ref(&app),
                "localhost:8585",
                "k",
                SnippetChoices {
                    access_log: None,
                    security_headers: true,
                    tunnel_peer: None,
                    own_extra,
                    own_certificate,
                },
            )
        };
        assert!(!text(false, "").contains("tls internal"));
        // Bottleship, another site, a subdomain and an app.
        assert_eq!(text(true, "").matches("\ttls internal\n").count(), 4);
        // The owner's own choice for Bottleship's address stays.
        assert_eq!(
            text(true, "tls me@example.com")
                .matches("\ttls internal\n")
                .count(),
            3
        );
        assert!(certificates_by_dns("{\n\tacme_dns cloudflare {env.T}\n}\n"));
        assert!(!certificates_by_dns("# acme_dns\nexample.com {\n}\n"));
    }
}
