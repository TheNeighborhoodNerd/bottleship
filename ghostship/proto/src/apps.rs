//! Which app answers on a web port (0.0.6): the fixed list of ports, the few
//! fixed addresses asked for on each, and what an app's answer contains.
//!
//! Part of the service check, only with the host's own `identify` word.
//! [`asks`] adds the services that aren't the web, by their own protocol.
//! [`prints`] adds the apps named by their title, a cookie or their server.
//! Matching happens on the host: only the port and the app's name from this
//! list go to Bottleship, which keeps a name only if the list has it for that
//! port. So a device can't put text of its own on a page.
//!
//! Port 9100 is never asked: many printers print whatever is sent to it.
//!
//! # Source
//!
//! Most ports, addresses and texts follow Scanopy's
//! (`backend/src/server/services/definitions`), adapted.
//! Scanopy: <https://github.com/scanopy/scanopy>, 0.20.5, read at commit
//! `0b6e79d`; copyright (C) 2025 mayanayza (as its LICENSE.md names it); GNU
//! Affero General Public License v3, AGPL-3.0-only (its `backend/Cargo.toml`
//! says "AGPL-3.0-only OR LicenseRef-Scanopy-Commercial"; the commercial
//! licence is a separate one we do not use). The licence text is
//! `licenses/AGPL-3.0-scanopy.txt`; the credit is in THIRD-PARTY-NOTICES.md.
//! Changes from Scanopy: a name that is an ordinary word, or one a page of
//! links could hold, counts only in the page's title; texts too weak to name
//! an app are left out or replaced by one only that app sends; at most [`MOST_PATHS`] addresses a port; addresses
//! that redirect in current versions (Uptime Kuma, Pi-hole, Prometheus,
//! Homarr, AdGuard Home, Home Assistant) are replaced by ones that answer,
//! checked against the apps themselves on 2026-12-21.

use serde::{Deserialize, Serialize};

use crate::services::MAX_ANSWER;

/// In a Hello: this Ghostship names the apps it recognises on more ports
/// ([`crate::services::Answered::apps`]), after `IdentifyWanted`.
pub const FEATURE_APPS: &str = "apps";
/// The most apps kept for one device.
pub const MOST_APPS: usize = 32;
/// The most addresses asked for on one port.
pub const MOST_PATHS: usize = 12;

/// An app recognised on a port: its name, exactly as the list has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortApp {
    pub port: u16,
    pub app: String,
}

pub mod asks;
mod prints;

/// Where in the answer the text must be (any case; never in the headers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sees {
    /// Anywhere in the page.
    Page(&'static str),
    /// In its `<title>`.
    Title(&'static str),
}

use Sees::{Page, Title};

/// App, port, address asked for, what it shows.
type Sign = (&'static str, u16, &'static str, Sees);

/// The ports asked over https, whatever the certificate: nothing secret is
/// sent, and the answer only has to look like the app.
const TLS_PORTS: [u16; 20] = [
    443, 1311, 2031, 2083, 2087, 2381, 3780, 5665, 6443, 7071, 8006, 8007, 8043, 8383, 8443, 8834,
    9251, 9392, 9443, 10000,
];

/// On one port, the addresses are asked for in this order and the first sign
/// that fits names the app: a more exact sign comes before a looser one.
const SIGNS: &[Sign] = &[
    // The web's own port.
    ("AdGuard Home", 80, "/login.html", Page("'account_theme'")),
    ("Docmost", 80, "/", Title("Docmost")),
    ("Firefly III", 80, "/", Title("Login to Firefly III")),
    ("FreePBX", 80, "/", Title("FreePBX")),
    ("Grocy", 80, "/", Page("grocy.css")),
    ("Homelable", 80, "/", Title("Homelable")),
    ("HP printer", 80, "/", Title("LaserJet")),
    ("HP printer", 80, "/", Title("DeskJet")),
    ("HP printer", 80, "/", Title("OfficeJet")),
    ("MikroTik RouterOS", 80, "/", Title("RouterOS")),
    ("ntfy", 80, "/", Title("ntfy web")),
    ("OpenMediaVault", 80, "/", Title("openmediavault")),
    (
        "OpenWrt",
        80,
        "/",
        Page("LuCI - Lua Configuration Interface"),
    ),
    ("OPNsense", 80, "/", Title("OPNsense")),
    ("pfSense", 80, "/", Title("pfSense")),
    ("QNAP NAS", 80, "/", Title("QNAP")),
    ("Syncthing", 80, "/", Page("ng-app=\"syncthing\"")),
    ("Synology DSM", 80, "/", Title("Synology")),
    ("Termix", 80, "/", Title("Termix")),
    ("TrueNAS", 80, "/", Title("TrueNAS")),
    ("Uptime Kuma", 80, "/", Title("Uptime Kuma")),
    (
        "WordPress",
        80,
        "/",
        Page("name=\"generator\" content=\"WordPress "),
    ),
    ("Tasmota", 80, "/", Page("by Theo Arends")),
    ("Grafana", 80, "/login", Page("app-grafana")),
    ("Pi-hole", 80, "/admin/login", Title("Pi-hole")),
    ("ownCloud", 80, "/status.php", Page("\"ownCloud\"")),
    (
        "Nextcloud",
        80,
        "/core/css/server.css",
        Page("Nextcloud GmbH"),
    ),
    (
        "FreshRSS",
        80,
        "/themes/manifest.json",
        Page("FreshRSS feed aggregator"),
    ),
    ("Zabbix", 80, "/zabbix/", Title("Zabbix")),
    // Nginx Proxy Manager's own page.
    ("NPMplus", 81, "/", Title("NPMplus")),
    ("Nginx Proxy Manager", 81, "/", Title("Nginx Proxy Manager")),
    // https.
    ("Docmost", 443, "/", Title("Docmost")),
    ("Firefly III", 443, "/", Title("Login to Firefly III")),
    ("Frigate", 443, "/", Title("Frigate")),
    ("Grocy", 443, "/", Page("grocy.css")),
    ("HP printer", 443, "/", Title("LaserJet")),
    ("HP printer", 443, "/", Title("DeskJet")),
    ("HP printer", 443, "/", Title("OfficeJet")),
    ("OPNsense", 443, "/", Title("OPNsense")),
    ("pfSense", 443, "/", Title("pfSense")),
    ("Termix", 443, "/", Title("Termix")),
    ("TrueNAS", 443, "/", Title("TrueNAS")),
    ("Pi-hole", 443, "/admin/login", Title("Pi-hole")),
    ("Appwrite", 443, "/console", Title("Appwrite")),
    // One app each, or a few.
    ("CUPS", 631, "/", Title("CUPS")),
    ("Pocket ID", 1411, "/app.webmanifest", Page("\"Pocket ID\"")),
    (
        "Caddy",
        2019,
        "/reverse_proxy/upstreams",
        Page("num_requests"),
    ),
    ("Ghost", 2368, "/", Page("content=\"Ghost ")),
    ("ntfy", 2856, "/", Title("ntfy web")),
    (
        "AdGuard Home",
        3000,
        "/install.html",
        Title("Setup AdGuard Home"),
    ),
    ("AdGuard Home", 3000, "/login.html", Page("'account_theme'")),
    ("Dockhand", 3000, "/", Page("dockhand-theme")),
    ("Docmost", 3000, "/", Title("Docmost")),
    ("Homelable", 3000, "/", Title("Homelable")),
    (
        "Jellystat",
        3000,
        "/",
        Page("Jellyfin stats for the masses"),
    ),
    ("Jellystat", 3000, "/", Title("Jellystat")),
    ("OpenSpeedTest", 3000, "/", Page("OpenSpeedTest-Server")),
    ("Grafana", 3000, "/login", Page("app-grafana")),
    (
        "Forgejo",
        3000,
        "/explore/repos",
        Page("Powered by Forgejo"),
    ),
    ("Gitea", 3000, "/explore/repos", Page("Powered by Gitea")),
    ("Homepage", 3000, "/site.webmanifest", Page("\"Homepage\"")),
    ("Jotty", 3000, "/site.webmanifest", Page("\"jotty")),
    ("Karakeep", 3000, "/manifest.json", Page("\"Karakeep\"")),
    ("OpenSpeedTest", 3001, "/", Page("OpenSpeedTest-Server")),
    (
        "Uptime Kuma",
        3001,
        "/manifest.json",
        Page("\"Uptime Kuma\""),
    ),
    ("Loki", 3100, "/metrics", Page("loki_build_info")),
    ("Ombi", 3579, "/", Page("<app-ombi>")),
    ("Nomad", 4646, "/v1/status/leader", Page(":4647")),
    ("Frigate", 5000, "/", Title("Frigate")),
    ("Dockge", 5001, "/", Title("Dockge")),
    (
        "Actual Budget",
        5006,
        "/manifest.webmanifest",
        Page("@actual-app/web"),
    ),
    ("slskd", 5030, "/", Title("slskd")),
    ("Memos", 5230, "/explore", Title("Memos")),
    ("Radicale", 5232, "/.web/", Title("Radicale Web Interface")),
    ("Flower (Celery)", 5555, "/", Title("Flower")),
    ("n8n", 5678, "/", Title("n8n")),
    ("Wizarr", 5690, "/static/manifest.json", Page("\"Wizarr\"")),
    ("NCPA", 5693, "/", Title("NCPA")),
    ("CouchDB", 5984, "/", Page("\"couchdb\"")),
    ("ESPHome", 6052, "/", Title("ESPHome")),
    ("BookLore", 6060, "/", Page("booklore-app")),
    ("Kubernetes", 6443, "/version", Page("\"kind\": \"Status\"")),
    ("Bazarr", 6767, "/", Title("Bazarr")),
    ("Profilarr", 6868, "/", Title("Profilarr")),
    ("OpenDesign", 7456, "/", Title("OpenDesign")),
    ("Autobrr", 7474, "/", Title("autobrr")),
    ("Neo4j", 7474, "/", Page("neo4j_version")),
    ("Homarr", 7575, "/auth/login", Title("Homarr")),
    ("Pulse", 7655, "/", Title("Pulse")),
    ("Bitbucket", 7990, "/", Title("Bitbucket")),
    ("Splunk", 8000, "/", Title("Splunk")),
    // Not its sign-in page, which opens a session.
    (
        "Seafile",
        80,
        "/api2/server-info/",
        Page("\"encrypted_library_version\":"),
    ),
    (
        "Seafile",
        443,
        "/api2/server-info/",
        Page("\"encrypted_library_version\":"),
    ),
    (
        "Seafile",
        8000,
        "/api2/server-info/",
        Page("\"encrypted_library_version\":"),
    ),
    (
        "Cloudflared",
        20241,
        "/metrics",
        Page("# HELP cloudflared_"),
    ),
    (
        "Paperless-ngx",
        8000,
        "/static/frontend/en-US/manifest.webmanifest",
        Page("\"Paperless-ngx\""),
    ),
    (
        "Vaultwarden",
        8000,
        "/manifest.json",
        Page("Vaultwarden Web"),
    ),
    (
        "Proxmox VE",
        8006,
        "/",
        Title("Proxmox Virtual Environment"),
    ),
    (
        "Proxmox Backup Server",
        8007,
        "/",
        Page("proxmox-backup-gui"),
    ),
    (
        "Google Cast",
        8008,
        "/setup/eureka_info",
        Page("cast_build_revision"),
    ),
    ("BIND 9", 8053, "/", Page("/bind9.xsl")),
    (
        "Mattermost",
        8065,
        "/api/v4/system/ping",
        Page("\"status\":\"OK\""),
    ),
    // Many apps share 8080.
    ("Ceph", 8080, "/", Title("Ceph")),
    ("Dozzle", 8080, "/", Title("Dozzle")),
    ("Firefly III", 8080, "/", Title("Login to Firefly III")),
    ("HP printer", 8080, "/", Title("LaserJet")),
    ("HP printer", 8080, "/", Title("DeskJet")),
    ("HP printer", 8080, "/", Title("OfficeJet")),
    ("LinkStack", 8080, "/", Title("LinkStack")),
    ("LubeLogger", 8080, "/", Title("Garage - LubeLogger")),
    ("qBittorrent", 8080, "/", Page("qBittorrent logo")),
    ("QNAP NAS", 8080, "/", Title("QNAP")),
    (
        "SABnzbd",
        8080,
        "/",
        Page("\"apple-mobile-web-app-title\" content=\"SABnzbd\""),
    ),
    ("SABnzbd", 8080, "/", Title("SABnzbd Quick-Start Wizard")),
    ("Tomcat", 8080, "/", Title("Apache Tomcat")),
    ("Domoticz", 8080, "/", Title("Domoticz")),
    ("Sensu", 8080, "/version", Page("\"sensu_backend\":")),
    ("Tyk", 8080, "/hello", Page("\"Tyk GW\"")),
    ("PeaNUT", 8080, "/", Title("PeaNUT")),
    ("PeaNUT", 8080, "/login", Title("PeaNUT")),
    ("Zigbee2MQTT", 8080, "/", Title("Zigbee2MQTT")),
    ("Dashy", 8080, "/manifest.json", Page("Dashy Web")),
    ("Gatus", 8080, "/manifest.json", Page("\"Gatus\"")),
    ("Glance", 8080, "/manifest.json", Page("\"Glance\"")),
    ("Open WebUI", 8080, "/manifest.json", Page("\"Open WebUI\"")),
    (
        "Stirling PDF",
        8080,
        "/manifest.json",
        Page("\"Stirling PDF\""),
    ),
    ("cAdvisor", 8080, "/containers/", Title("cAdvisor")),
    ("openHAB", 8080, "/rest/", Page("\"measurementSystem\":")),
    (
        "Samsung TV",
        8080,
        "/ws/apps/Netflix",
        Page("urn:dial-multiscreen-org:schemas:dial"),
    ),
    (
        "CrowdSec",
        8080,
        "/v1/allowlists",
        Page("cookie token is empty"),
    ),
    (
        "PowerDNS",
        8081,
        "/",
        Title("PowerDNS Authoritative Server Monitor"),
    ),
    ("MeTube", 8081, "/manifest.webmanifest", Page("\"MeTube\"")),
    ("Calibre-Web", 8083, "/login", Title("Calibre-Web |")),
    ("Shelfmark", 8084, "/", Title("Shelfmark")),
    ("Unimus", 8085, "/", Title("Unimus")),
    ("Bamboo", 8085, "/", Title("Bamboo")),
    ("Beszel", 8090, "/", Title("Beszel")),
    ("qBittorrent", 8090, "/", Page("qBittorrent logo")),
    ("Confluence", 8090, "/", Title("Confluence")),
    ("Z-Wave JS UI", 8091, "/", Title("Z-Wave JS UI")),
    // Beside Jellyfin, which has the port's own question.
    (
        "Emby",
        8096,
        "/emby/System/Info/Public",
        Page("\"RemoteAddresses\":["),
    ),
    ("TeamCity", 8111, "/login.html", Title("TeamCity")),
    (
        "Home Assistant",
        8123,
        "/manifest.json",
        Page("\"Home Assistant\""),
    ),
    ("Jump", 8123, "/", Title("Jump")),
    ("Tautulli", 8181, "/", Title("Tautulli")),
    ("Tautulli", 8181, "/auth/login", Title("Tautulli")),
    ("Elastic APM", 8200, "/", Page("\"publish_ready\":")),
    ("Duplicati", 8200, "/ngclient/", Title("Duplicati")),
    (
        "Duplicati",
        8200,
        "/ngax/index.html",
        Page("ng-app=\"backupApp\""),
    ),
    (
        "Vault",
        8200,
        "/v1/sys/health",
        Page("\"performance_standby\":"),
    ),
    ("NATS", 8222, "/varz", Page("\"server_id\"")),
    ("Syncthing", 8384, "/", Page("ng-app=\"syncthing\"")),
    (
        "HAProxy",
        8404,
        "/stats",
        Page("Statistics Report for HAProxy"),
    ),
    ("Jitsi Meet", 8443, "/", Page("jitsilogo.png")),
    (
        "Proxmox Datacenter Manager",
        8443,
        "/",
        Page("pdm-ui_bundle.js"),
    ),
    ("UniFi", 8443, "/manage", Title("UniFi")),
    ("Consul", 8500, "/ui/", Title("Consul by HashiCorp")),
    ("Authentik", 9000, "/", Page("window.authentik")),
    ("Graylog", 9000, "/", Title("Graylog")),
    ("Mealie", 9000, "/", Title("Mealie")),
    ("Portainer", 9000, "/", Page("ng-app=\"portainer\"")),
    ("Promtail", 9080, "/metrics", Page("promtail_build_info")),
    ("Prometheus", 9090, "/query", Title("Prometheus")),
    ("Prometheus", 9090, "/graph", Title("Prometheus")),
    ("Elasticsearch", 9200, "/", Page("lucene_version")),
    ("Zipkin", 9411, "/health", Page("\"zipkin\"")),
    ("Authentik", 9443, "/", Page("window.authentik")),
    ("Portainer", 9443, "/", Page("ng-app=\"portainer\"")),
    (
        "NVIDIA GPU Exporter",
        9835,
        "/metrics",
        Page("nvidia_gpu_exporter"),
    ),
    ("Backrest", 9898, "/", Title("Backrest")),
    ("WGDashboard", 10086, "/", Title("WGDashboard")),
    (
        "Mendelson AS2",
        8443,
        "/as2/HttpReceiver",
        Page("mendelson"),
    ),
    ("Cleanuparr", 11011, "/", Title("Cleanuparr")),
    ("Ollama", 11434, "/", Page("Ollama is running")),
    ("CoolerControl", 11987, "/", Title("CoolerControl")),
    (
        "Audiobookshelf",
        13378,
        "/status",
        Page("\"app\":\"audiobookshelf\""),
    ),
    ("RabbitMQ", 15672, "/", Title("RabbitMQ")),
    ("Jaeger", 16686, "/", Title("Jaeger")),
    ("Netdata", 19999, "/api/v1/info", Page("netdata")),
    ("RustDesk", 21114, "/", Title("RustDesk API Admin")),
    ("Serviio", 23423, "/rest/application", Page("<serviioId>")),
    ("Komga", 25600, "/", Title("Komga")),
    ("Glances", 61208, "/", Title("Glances")),
    ("Glances", 61208, "/openapi.json", Page("Glances API")),
];

/// Every app, port and web address in both lists, in the order they are asked.
fn every() -> impl Iterator<Item = (&'static str, u16, &'static str)> {
    let signs = SIGNS
        .iter()
        .map(|(app, port, path, _)| (*app, *port, *path));
    signs.chain(
        prints::PRINTS
            .iter()
            .flat_map(|(app, ports, path, ..)| ports.iter().map(move |port| (*app, *port, *path))),
    )
}

/// Every name and its port: the web's, and the other protocols' ([`asks`]).
fn every_name() -> impl Iterator<Item = (&'static str, u16)> {
    every()
        .map(|(app, port, _)| (app, port))
        .chain(asks::every())
}

/// Every port asked, in order.
pub fn ports() -> Vec<u16> {
    let mut ports: Vec<u16> = every_name().map(|(_, port)| port).collect();
    ports.sort_unstable();
    ports.dedup();
    ports
}

/// How many different apps the lists can name.
pub fn how_many() -> usize {
    let mut names: Vec<&str> = every_name().map(|(app, _)| app).collect();
    names.sort_unstable();
    names.dedup();
    names.len()
}

/// The web addresses asked for on a port, in order; none for the ports of
/// [`asks`].
pub fn paths(port: u16) -> Vec<&'static str> {
    let mut paths: Vec<&'static str> = Vec::new();
    for (_, _, path) in every().filter(|(_, at, _)| *at == port) {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// The apps that can be recognised on a port.
pub fn names(port: u16) -> Vec<&'static str> {
    let own = every_name().filter(|(_, at)| *at == port);
    own.map(|(app, _)| app).collect()
}

/// Whether a port is asked over https.
pub fn over_tls(port: u16) -> bool {
    TLS_PORTS.contains(&port)
}

/// The name as the lists have it, if this app can be recognised on this port.
pub fn known(port: u16, app: &str) -> Option<&'static str> {
    every_name()
        .find(|(name, at)| *at == port && *name == app)
        .map(|(name, _)| name)
}

/// The request sent: a plain GET, nothing about the asker.
pub fn request(ip: &str, port: u16, path: &str) -> String {
    let usual = port == if over_tls(port) { 443 } else { 80 };
    let host = if usual {
        ip.to_string()
    } else {
        format!("{ip}:{port}")
    };
    format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nAccept: */*\r\nConnection: close\r\n\r\n")
}

/// An answer's headers and page, if it is one.
fn parts(answer: &[u8]) -> Option<(&[u8], &[u8])> {
    let answer = &answer[..answer.len().min(MAX_ANSWER)];
    if !answer.starts_with(b"HTTP/1.") {
        return None;
    }
    let at = answer.windows(4).position(|w| w == b"\r\n\r\n")?;
    Some((&answer[..at], &answer[at + 4..]))
}

/// The page, without the address asked for: "No page at /themes/…", an error
/// that repeats it, says nothing about the app.
fn page_of(page: &[u8], path: &str) -> String {
    let page = String::from_utf8_lossy(page);
    if path.len() > 1 {
        page.replace(path, "")
    } else {
        page.into_owned()
    }
}

/// The app a page is from by its own words ([`SIGNS`]). True of the first
/// part of a page too, so the rest need not be waited for.
pub fn by_page(port: u16, path: &str, answer: &[u8]) -> Option<&'static str> {
    let (_, page) = parts(answer)?;
    let page = page_of(page, path).to_ascii_lowercase();
    let title = title(&page);
    SIGNS
        .iter()
        .filter(|(_, sign_port, sign_path, _)| *sign_port == port && *sign_path == path)
        .find(|(_, _, _, sees)| match sees {
            Page(text) => page.contains(&text.to_ascii_lowercase()),
            Title(text) => title.is_some_and(|title| title.contains(&text.to_ascii_lowercase())),
        })
        .map(|(app, ..)| *app)
}

/// The app a whole answer to `path` on `port` is from, if the lists have it:
/// by its page, else by its title, cookies or server ([`prints`]). A cookie
/// can be of something in front of the app, so the page goes first.
pub fn recognise(port: u16, path: &str, answer: &[u8]) -> Option<&'static str> {
    by_page(port, path, answer).or_else(|| {
        let (head, page) = parts(answer)?;
        let head = String::from_utf8_lossy(head);
        let headers: Vec<(String, &str)> = head
            .lines()
            .skip(1)
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim()))
            .collect();
        let page = page_of(page, path);
        prints::find(port, path, title(&page).map(str::trim), &headers)
    })
}

/// The text of a page's first `<title>`, as written.
fn title(page: &str) -> Option<&str> {
    // ASCII lower case keeps every byte's place.
    let lower = page.to_ascii_lowercase();
    let from = lower.find("<title")?;
    let from = from + lower[from..].find('>')? + 1;
    let to = from + lower[from..].find("</title")?;
    page.get(from..to)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn page(body: &str) -> Vec<u8> {
        format!("HTTP/1.1 200 OK\r\nServer: made-up\r\n\r\n{body}").into_bytes()
    }

    #[test]
    fn every_sign_is_plain_and_names_its_own_app() {
        for (app, port, path, sees) in SIGNS {
            assert!(path.starts_with('/') && path.is_ascii() && !path.contains(' '));
            let (Page(text) | Title(text)) = sees;
            assert!(text.len() >= 3, "{app}: too short to name anything");
            let body = match sees {
                Page(text) => format!("<html>{text}</html>"),
                Title(text) => format!("<html><title lang=en>{text}</title></html>"),
            };
            let found = recognise(*port, path, &page(&body)).unwrap();
            assert!(
                known(*port, found).is_some() && (found == *app || matches!(sees, Title(_))),
                "{app} on {port} is taken for {found}"
            );
        }
    }

    #[test]
    fn few_questions_a_port_and_never_a_printers_raw_port() {
        for port in ports() {
            assert!(paths(port).len() <= MOST_PATHS, "{port}");
            // The web or its own protocol, never both.
            assert_eq!(paths(port).is_empty(), asks::is_asked(port), "{port}");
        }
        assert!(!ports().contains(&9100), "a printer prints what it is sent");
        assert!(how_many() > 300);
        assert!(TLS_PORTS.iter().all(|port| ports().contains(port)));
    }

    #[test]
    fn a_link_an_error_or_a_header_names_no_app() {
        // A page of links to other apps.
        let links = page("<title>My apps</title><a>pfSense</a> <a>Uptime Kuma</a> <a>TrueNAS</a>");
        assert_eq!(recognise(80, "/", &links), None);
        let links =
            page("<title>Home</title><p>FortiGate, APC by Schneider Electric, AdGuard Home");
        for (port, path) in [(80, "/"), (80, "/login.html"), (443, "/"), (443, "/login")] {
            assert_eq!(recognise(port, path, &links), None);
        }
        // An error that repeats the address.
        let echo = page("Cannot GET /zabbix/");
        assert_eq!(recognise(80, "/zabbix/", &echo), None);
        let header = b"HTTP/1.1 200 OK\r\nX-From: Ollama is running\r\n\r\nhello";
        assert_eq!(recognise(11434, "/", header), None);
        assert_eq!(recognise(11434, "/", b"Ollama is running"), None);
        assert_eq!(recognise(11434, "/", b""), None);
    }

    #[test]
    fn a_title_a_cookie_or_the_server_names_an_app_but_the_page_goes_first() {
        let cookie = |body: &str| {
            format!("HTTP/1.1 302 Found\r\nSet-Cookie: BIGipServerpool=1; path=/\r\n\r\n{body}")
                .into_bytes()
        };
        assert_eq!(recognise(443, "/", &cookie("")), Some("F5 BIG-IP"));
        let behind = cookie("<title>TrueNAS</title>");
        assert_eq!(recognise(443, "/", &behind), Some("TrueNAS"));
        assert_eq!(by_page(443, "/", &cookie("")), None);
        let lines = page("<TITLE>\n  Login - Adminer\n</TITLE>");
        assert_eq!(recognise(8080, "/", &lines), Some("Adminer"));
        assert_eq!(known(8080, "Adminer"), Some("Adminer"));
        assert_eq!(known(443, "Adminer"), None);
    }

    #[test]
    fn the_right_app_on_a_shared_port() {
        let gitea = page("<footer>Powered by Gitea</footer>");
        assert_eq!(recognise(3000, "/explore/repos", &gitea), Some("Gitea"));
        let forgejo = page("<footer>Powered by Forgejo</footer>");
        assert_eq!(recognise(3000, "/explore/repos", &forgejo), Some("Forgejo"));
        // The same words on another port or address mean nothing.
        assert_eq!(recognise(3000, "/", &gitea), None);
        assert_eq!(recognise(3001, "/explore/repos", &gitea), None);
    }

    #[test]
    fn only_names_from_the_list_are_known() {
        assert_eq!(known(9000, "Portainer"), Some("Portainer"));
        assert_eq!(known(80, "Portainer"), None);
        assert_eq!(known(9000, "<b>mine</b>"), None);
    }

    #[test]
    fn the_request_says_nothing_about_the_asker() {
        assert_eq!(
            request("192.0.2.7", 3001, "/manifest.json"),
            "GET /manifest.json HTTP/1.1\r\nHost: 192.0.2.7:3001\r\nAccept: */*\r\nConnection: close\r\n\r\n"
        );
        assert!(request("192.0.2.7", 443, "/").contains("\r\nHost: 192.0.2.7\r\n"));
    }
}
