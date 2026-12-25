//! More apps named by one short value of their answer: the page's title, a
//! cookie it sets, the server's name, the sign-in it asks for, or a header
//! of its own.
//!
//! # Source
//!
//! Most patterns are Rapid7 Recog's (<https://github.com/rapid7/recog>,
//! release 3.3.2: `html_title.xml`, `http_cookies.xml`, `http_servers.xml`,
//! `http_wwwauth.xml`; BSD-2-Clause, `licenses/BSD-2-Clause-recog.txt`),
//! shortened, since only the app's name is wanted. Which app is looked for on
//! which port follows Scanopy (see [`super`]). Both are credited in
//! THIRD-PARTY-NOTICES.md. Changes: titles any page could have are left out.
//! The last part, by a header or an address of its own, follows Scanopy's
//! `Header` and `Endpoint` patterns. Where an app itself answered otherwise
//! on 2026-12-21, its own answer is used: Gogs, Jupyter, Keycloak, Nexus
//! Repository, Redis Commander, Solr and Traefik among them.

use std::sync::LazyLock;

use regex::Regex;

/// Which value of the answer a pattern reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reads {
    /// The page's `<title>`.
    Title,
    /// One `Set-Cookie`.
    Cookie,
    /// The `Server` header.
    Server,
    /// The `WWW-Authenticate` header.
    SignIn,
    /// Another header, by its lower case name.
    Header(&'static str),
}

use Reads::{Cookie, Header, Server, SignIn, Title};

/// App, ports, address asked for, the value read, its pattern.
type Print = (
    &'static str,
    &'static [u16],
    &'static str,
    Reads,
    &'static str,
);

#[rustfmt::skip]
pub(super) const PRINTS: &[Print] = &[
    ("3CX", &[5000], "/", Title, r"^3CX Phone System Management Console$"),
    ("Adminer", &[80, 8080], "/", Title, r"^Login - Adminer$"),
    ("Adminer", &[80, 8080], "/", Cookie, r"^adminer_(?:sid|key)="),
    ("APC", &[80, 443], "/", SignIn, r#"^(?:Basic|Digest) realm="APC Management Card""#),
    ("Apache Airflow", &[8080], "/", Title, r"^Airflow(?: - (?:Login|DAGs))?$"),
    ("Apache Druid", &[8888], "/", Title, r"^(?:Apache Druid|Druid Console|Legacy Coordinator Console)$"),
    ("Apache Druid", &[8888], "/unified-console.html", Title, r"^Apache Druid$"),
    ("Apache Flink", &[8081], "/", Title, r"^Apache Flink Web Dashboard$"),
    ("Apache Solr", &[8983], "/solr/", Title, r"^Solr Admin$"),
    ("Apache Spark", &[4040, 8080], "/", Title, r"^Spark (?:Master|Worker) at \S+$"),
    ("Apache Superset", &[8088], "/login/", Title, r"^Superset$"),
    ("Aruba ClearPass", &[443], "/", Title, r"^ClearPass - Aruba Networks$"),
    ("Atlassian Fisheye", &[8060], "/", Cookie, r"^FESESSIONID="),
    ("AVTECH DVR", &[80, 88], "/", Title, r"(?i)^AVTECH Device Manager$"),
    ("Blue Coat ProxySG", &[443, 8082], "/", Cookie, r"^BCSI-CS-[0-9A-Za-z]+="),
    ("Bugzilla", &[80, 443], "/", Cookie, r"^Bugzilla_login_request_cookie="),
    ("Cacti", &[80, 443], "/", Title, r"^Login to Cacti$"),
    ("Check Point Gateway", &[443], "/", Server, r"^(?:Check Point SVN foundation|CPWS)$"),
    ("Chronograf", &[8888], "/", Title, r"^Chronograf$"),
    ("Cisco ASDM", &[443], "/", Title, r"^Cisco ASDM \S+$"),
    ("Citrix Hypervisor", &[443], "/", Title, r"^(?:Welcome to Citrix )?(?:XenServer|Hypervisor) [0-9.]+$"),
    ("Citrix NetScaler", &[80, 443], "/", Title, r"^(?:Netscaler Gateway|Citrix (?:NetScaler|ADC) SDX)$"),
    ("Citrix NetScaler", &[80, 443], "/", Cookie, r"^NSC_(?:AAAC|BASEURL|CERT|DLGE|EPAC|TASS|TEMP|TMA[APS]|PERS|USER)="),
    ("CloudPanel", &[8443], "/", Title, r"^CloudPanel \| Log In$"),
    ("CloudPanel", &[8443], "/", Cookie, r"^cloudpanel="),
    ("CockroachDB", &[8080], "/", Title, r"^Cockroach Console$"),
    ("Control Web Panel", &[2030, 2031], "/", Title, r"^(?:Login \| Control WebPanel|CWP \| User)$"),
    ("Control Web Panel", &[2030, 2031], "/", Cookie, r"^cwpsrv-[0-9a-f]{32}="),
    ("Control Web Panel", &[2030, 2031], "/", Server, r"(?i)^cwpsrv$"),
    ("cPanel", &[2083, 2087], "/", Title, r"^(?:cPanel|WHM) Login$"),
    ("cPanel", &[2083, 2087], "/", SignIn, r#"(?i)realm="cpanel""#),
    ("CrushFTP", &[443, 8080], "/", Title, r"^CrushFTP WebInterface$"),
    ("Dell OpenManage", &[443, 1311], "/", Title, r"^Open Manage(?:&trade;|™)$"),
    ("F5 BIG-IP", &[443], "/", Cookie, r"(?i)^(?:BIGipServer|BigIPCookie)[^=]*="),
    ("F5 BIG-IP", &[443], "/", Server, r"^(?:BigIP|BIG-IP)$"),
    ("Fortinet", &[443], "/", Title, r"^FortiGate$"),
    ("Fortinet", &[443], "/", Server, r"^x{8}-x{5}$"),
    ("Drone", &[80, 443], "/welcome", Title, r"^Drone CI$"),
    ("Gerrit", &[8080], "/", Title, r"^Gerrit Code Review$"),
    ("GoAnywhere MFT", &[8000, 8001], "/", Title, r"^GoAnywhere (?:\d|Web Client - Login$)"),
    ("Gogs", &[3000], "/", Cookie, r"^i_like_gog(?:s|its)="),
    ("Greenbone Security Assistant", &[443, 9392], "/", Title, r"^Greenbone Security (?:Assistant|Manager)"),
    ("Hikvision", &[80, 443], "/", Server, r"^(?:Hikvision|DNVRS|DVRDVS)-Webs$"),
    ("Hikvision", &[80, 443], "/", SignIn, r#"(?i)^(?:Basic|Digest) realm="hikvision""#),
    ("HP System Management Homepage", &[2381], "/", Cookie, r"^Compaq-HMMD="),
    ("HP System Management Homepage", &[2381], "/", Server, r"^HPSMH$"),
    ("IBM Spectrum Protect", &[443, 11090], "/", Title, r"^IBM (?:Tivoli Storage|FlashCopy) Manager$"),
    ("IBM Spectrum Protect", &[443, 11090], "/", Server, r"^TSM_HTTP/\d"),
    ("Ignition Gateway", &[8043, 8088], "/", Title, r" - Ignition Gateway$"),
    ("Ivanti Endpoint Manager Agent", &[9595], "/", Title, r"LANDesk\(R\) Management Agent$"),
    ("Ivanti Endpoint Manager Agent", &[9595], "/", Server, r"^LANDesk Management Agent/"),
    ("Jamf Pro", &[443, 8443], "/", Title, r"^Jamf Pro Login - Jamf Pro v\S+$"),
    ("JBoss", &[8080, 9990], "/", Title, r"^Welcome to (?:WildFly|JBoss)\b"),
    ("JBoss", &[8080, 9990], "/", Title, r"^(?:JBoss )?EAP [\d.]+$"),
    ("JBoss", &[8080, 9990], "/", Server, r"^(?:Servlet.*JBoss|JBoss-EAP/\d)"),
    ("Jupyter", &[8000, 8888], "/", Title, r"^(?:Jupyter Notebook|JupyterLab|JupyterHub|Home Page - Select or create a notebook)$"),
    ("Jupyter", &[8888], "/login", Title, r"^Jupyter (?:Server|Notebook)$"),
    ("Jupyter", &[8000], "/hub/login", Title, r"^JupyterHub$"),
    ("Kibana", &[5601], "/", Title, r"^(?:Elastic\s+)?Kibana$"),
    ("Kibana", &[5601], "/login", Title, r"^(?:Elastic|Kibana)$"),
    ("Kiwi Syslog Server", &[8088], "/", Title, r"^(?:Login Gateway|Session Error) - Kiwi Syslog Web Access$"),
    ("Kubernetes Dashboard", &[443, 8443], "/", Title, r"^Kubernetes Dashboard$"),
    ("Lansweeper", &[81, 443], "/", Title, r"^Lansweeper (?:- Login|First Run Wizard)$"),
    ("LibreNMS", &[80, 443], "/login", Title, r"^LibreNMS$"),
    ("ManageEngine Access Manager Plus", &[9443], "/", Title, r"^ManageEngine Access Manager Plus$"),
    ("ManageEngine ADAudit Plus", &[8081], "/", Title, r"^ADAudit Plus$"),
    ("ManageEngine ADAudit Plus", &[8081], "/", Cookie, r"^(?:JSESSIONIDADAP|adapcsrf)="),
    ("ManageEngine ADManager Plus", &[8080, 8443], "/", Title, r"^ManageEngine - ADManager Plus$"),
    ("ManageEngine ADManager Plus", &[8080, 8443], "/", Cookie, r"^(?:JSESSIONIDADMP|admpcsrf|ad360csrf)="),
    ("ManageEngine ADSelfService Plus", &[8888, 9251], "/", Cookie, r"^(?:JSESSIONIDADSSP|adscsrf)="),
    ("ManageEngine AssetExplorer", &[8011], "/", Title, r"^ManageEngine AssetExplorer$"),
    ("ManageEngine Endpoint Central", &[8020, 8383], "/", Title, r"^ManageEngine (?:Desktop Central 9|Endpoint Central)$"),
    ("ManageEngine OpManager", &[443, 8060], "/", Title, r"^ManageEngine OpManager$"),
    ("ManageEngine PAM360", &[7272, 8282], "/", Title, r"^ManageEngine (?:PAM360|PasswordManager Pro)$"),
    ("ManageEngine PAM360", &[7272, 8282], "/", Server, r"^(?:PAM360|PMP)$"),
    ("ManageEngine ServiceDesk Plus", &[443, 8080], "/", Title, r"^ManageEngine ServiceDesk Plus(?: - MSP)?$"),
    ("Metabase", &[3000], "/", Title, r"^Metabase$"),
    ("mongo-express", &[8081], "/", Title, r"^Home - Mongo Express$"),
    ("mongo-express", &[8081], "/", Cookie, r"^mongo-express="),
    ("Monit", &[2812], "/", Server, r"^monit [\d.]+$"),
    ("Monit", &[2812], "/", SignIn, r#"^(?:Basic|Digest) realm="monit""#),
    ("Moodle", &[80, 443], "/", Cookie, r"^MoodleSession="),
    ("MOVEit Transfer", &[443], "/", Cookie, r"^(?:DMZCookieTest|MIDMZLang|siLockLongTermInstID)="),
    ("N-able N-central", &[443], "/", Title, r"^N-central Login Redirect$"),
    ("Nagios", &[80, 443], "/", SignIn, r#"^(?:Basic|Digest) realm="Nagios Access""#),
    ("Nagios", &[80, 443], "/nagios/", SignIn, r#"^(?:Basic|Digest) realm="Nagios Access""#),
    ("Nexus Repository", &[8081], "/", Title, r"^(?:Sonatype Nexus Repository|Nexus Repository Manager)$"),
    ("Nexus Repository", &[8081], "/", Server, r"^Nexus/\d"),
    ("noVNC", &[6080], "/", Title, r"^noVNC$"),
    ("noVNC", &[6080], "/vnc.html", Title, r"^noVNC$"),
    ("ntopng", &[3000], "/", Title, r"^Welcome to ntopng$"),
    ("ntopng", &[3000], "/", Server, r"^ntopng \d"),
    ("Observium", &[80, 443], "/", Title, r"^Observium\b"),
    ("Observium", &[80, 443], "/", Cookie, r"^OBSID="),
    ("Octopus Deploy", &[80, 443], "/", Title, r"^Octopus Deploy$"),
    ("Openfire", &[9090], "/login.jsp", Title, r"^Openfire Admin Console$"),
    ("Opengear Console Server", &[443], "/", Title, r"^\S+ - Opengear Management Console$"),
    ("OpenStack Horizon", &[80, 443], "/", Title, r"^Login - OpenStack Dashboard$"),
    ("Oracle Access Manager", &[443], "/", Title, r"^(?:Bad Oracle Access Manager Request|Oracle Access Manager Operation Error)$"),
    ("Oracle Secure Global Desktop", &[443], "/", Title, r"^Oracle Secure Global Desktop\b"),
    ("Oracle WebLogic", &[7001], "/", Cookie, r"^WebLogicSession="),
    ("Oracle WebLogic", &[7001], "/", Server, r"^WebLogic (?:WebLogic )?Server \d"),
    ("phpMyAdmin", &[80, 443], "/", Title, r"^(?:\S+ / \S+ \| )?phpMyAdmin\b"),
    ("phpMyAdmin", &[80, 443], "/", Cookie, r"^phpMyAdmin="),
    ("Plesk", &[8443, 8880], "/", Title, r"^(?:Parallels )?Plesk (?:(?:Onyx|Panel|Obsidian) )?[\d.]+"),
    ("Plesk", &[8443, 8880], "/", Title, r"(?i)^Default (?:Parallels )?Plesk (?:Panel )?Page$"),
    ("Plesk", &[8443, 8880], "/", Server, r"^sw-cp-server$"),
    ("PRTG Network Monitor", &[80, 443], "/", Title, r"PRTG Network Monitor"),
    ("PRTG Network Monitor", &[80, 443], "/", Server, r"^PRTG(?:/|$)"),
    ("Pulse Connect Secure", &[443], "/", Title, r"^Pulse Connect Secure - SSL"),
    ("Pulse Connect Secure", &[443], "/", Cookie, r"^DSSignInURL=/"),
    ("R1Soft Server Backup Manager", &[80, 443], "/", Title, r"^Server Backup Manager SE\b"),
    ("Rapid7 InsightVM", &[3780], "/", Title, r"^(?:(?:Insight)?VM|Nexpose) Security Console :: Login$"),
    ("Rapid7 InsightVM", &[3780], "/", Server, r"^(?:NSC/\S+ \(JVM\)|Security Console)$"),
    ("Rancher", &[80, 443, 8443], "/", Header("x-api-cattle-auth"), r"^(?:true|false)$"),
    ("Redis Commander", &[8081], "/", Title, r"^Redis Commander\b"),
    ("Redmine", &[80, 3000], "/", Title, r"^Redmine(?: 500 error)?$"),
    ("Redmine", &[80, 3000], "/", Cookie, r"^_redmine_session="),
    ("Restic", &[8000], "/", SignIn, r#"^Basic realm="rest-server""#),
    ("Roundcube", &[80, 443], "/", Title, r"^Roundcube Webmail :: "),
    ("Roundcube", &[80, 443], "/", Cookie, r"^roundcube_sessid="),
    ("Rundeck", &[4440], "/user/login", Title, r"(?i)^Rundeck(?: Enterprise)? - Login$"),
    // Outside production it says which environment.
    ("Sidekiq", &[3000], "/sidekiq", Title, r"^(?:\[[^\]]+\] )?Sidekiq$"),
    ("SAP NetWeaver", &[8000, 50000], "/", Title, r"^(?:SAP NetWeaver Application Server Java|SAP&#x20;NetWeaver&#x20;Portal)$"),
    ("Shell In A Box", &[4200], "/", Title, r"^Shell In A Box$"),
    ("SolarWinds Orion", &[443, 8787], "/", Title, r"^SolarWinds Orion$"),
    ("SonarQube", &[9000], "/", Title, r"^SonarQube\b"),
    ("SonicWall UMA", &[443], "/", Title, r"^SonicWall Universal Management Suite v\d"),
    ("Spiceworks", &[9675, 9676], "/", Title, r"^Spiceworks(?: Server Busy| Help Desk)?$"),
    ("Supervisor", &[9001], "/", Title, r"^Supervisor Status$"),
    ("Switchvox", &[443], "/", Title, r"(?i)\bswitchvox\b"),
    ("Symantec Endpoint Protection Manager", &[8443, 9090], "/", Title, r"^Symantec Endpoint Protection Manager$"),
    ("Symantec Endpoint Protection Manager", &[8443, 9090], "/", Server, r"^(?:SEPM|Symantec Endpoint Protection Manager)$"),
    ("Tenable Nessus", &[8834], "/", Title, r"^Nessus\b"),
    ("Twonky Media Server", &[9000], "/", Title, r"^Twonky(?: ?Server|Media(?: server media browser)?)?$"),
    ("Unraid", &[80, 443], "/", Cookie, r"^unraid_"),
    ("Unraid", &[80, 443], "/login", Cookie, r"^unraid_"),
    // Their page writes its title with a script.
    ("VMware ESXi", &[443], "/", Title, r"\bID_EESX_Welcome\b"),
    ("VMware vCenter", &[443], "/", Title, r"\bID_VC_Welcome\b"),
    ("VMware Horizon", &[443], "/", Title, r"^VMware(?: |&nbsp;)(?:Horizon(?: View)?|View Portal)$"),
    ("VMware Site Recovery Manager", &[443], "/", Title, r"^Welcome to VMware Site Recovery Manager$"),
    ("WatchGuard Fireware", &[443, 8080], "/", Title, r"^Fireware XTM User Authentication$"),
    ("Webmin", &[10000], "/", Title, r"^Login to (?:Web|User)min$"),
    ("Wowza Streaming Engine", &[8087, 8088], "/", Title, r"^Wowza Streaming Engine \d"),
    ("Wowza Streaming Engine", &[8087, 8088], "/", Server, r"^WowzaStreamingEngine/\d"),
    ("WSO2", &[9443], "/", Title, r"^(?:WSO2 |\[Publisher Portal\]WSO2 )"),
    ("WSO2", &[9443], "/", Server, r"^WSO2 Carbon Server$"),
    ("Zimbra", &[443, 7071], "/", Title, r"^Zimbra (?:Web Client Sign In|Administration)$"),
    ("Zimbra", &[443, 7071], "/", Cookie, r"^(?:ZM_(?:TEST|LOGIN_CSRF)|ZA_(?:SKIN|TEST))="),
    // By a header or an address of their own.
    ("ActiveMQ", &[8161], "/", SignIn, r#"(?i)realm="ActiveMQRealm""#),
    ("AirPlay receiver", &[5000, 7000], "/", Server, r"^AirTunes/"),
    ("Cisco APIC", &[443], "/", Title, r"^APIC$"),
    ("Argo CD", &[443, 8080], "/", Title, r"^Argo CD$"),
    ("AWX", &[80, 443], "/", Title, r"^AWX$"),
    ("BigBlueButton", &[80, 443], "/", Title, r"^BigBlueButton\b"),
    ("Bitwarden", &[80, 443], "/", Title, r"^Bitwarden\b"),
    ("BookStack", &[80, 443], "/", Cookie, r"^bookstack_session="),
    ("Calibre", &[8080, 8081], "/", Server, r"^calibre "),
    ("Cockpit", &[9090], "/", Cookie, r"^cockpit="),
    ("Dawarich", &[3000], "/api/v1/health", Header("x-dawarich-version"), ""),
    ("Discourse", &[80, 443], "/", Header("x-discourse-route"), ""),
    ("GitLab", &[80, 443], "/", Header("x-gitlab-meta"), ""),
    ("GitLab", &[80, 443], "/", Cookie, r"^_gitlab_session="),
    ("Icinga", &[5665], "/", SignIn, r#"realm="Icinga 2""#),
    ("InfluxDB", &[8086], "/ping", Header("x-influxdb-version"), ""),
    ("Jenkins", &[80, 443, 8080], "/", Header("x-jenkins"), ""),
    ("Jira", &[8080], "/", Cookie, r"^atlassian\.xsrf\.token="),
    ("Keycloak", &[8080], "/", Title, r"^Welcome to Keycloak$"),
    ("Kong", &[8001], "/", Server, r"^kong/\d"),
    ("mailcow", &[443], "/", Title, r"^mailcow UI$"),
    ("MinIO", &[9000], "/", Server, r"^MinIO"),
    ("Netflix (NRDP)", &[9080], "/", Server, r"^NRDP/"),
    ("netboot.xyz", &[3000], "/", Title, r"^netboot\.xyz\b"),
    ("Outlook Web Access", &[443], "/owa/", Header("x-owa-version"), ""),
    ("Philips Hue Bridge", &[80], "/", Title, r"^hue personal wireless lighting$"),
    ("Rocket.Chat", &[3000], "/", Title, r"^Rocket\.Chat$"),
    ("Roku", &[8060], "/", Server, r"^Roku[/ ]"),
    ("Sentry", &[9000], "/auth/login/", Title, r"^Login \| Sentry$"),
    ("Tenable Security Center", &[443], "/", Title, r"^Tenable(?:\.sc| Security Center)$"),
    ("TP-Link Kasa", &[80], "/", Server, r"^SHIP 2\.0$"),
    ("Traefik", &[8080], "/dashboard/", Title, r"^Traefik\b"),
    ("UPnP router", &[5000], "/", Server, r"\bMiniUPnPd/"),
    ("Wazuh", &[443], "/app/login", Title, r"^Wazuh$"),
    // What other apps run on: only if nothing above fits.
    ("Spring Boot", &[8080, 8081], "/actuator/health", Header("content-type"), r"^application/vnd\.spring-boot\.actuator"),
    ("Microsoft IIS", &[80, 443], "/", Server, r"^Microsoft-IIS/\d"),
];

/// The patterns, compiled once, in the table's order. One that doesn't
/// compile matches nothing (a test makes sure all do).
static COMPILED: LazyLock<Vec<Option<Regex>>> = LazyLock::new(|| {
    let patterns = PRINTS.iter().map(|(_, _, _, _, pattern)| *pattern);
    patterns.map(|pattern| Regex::new(pattern).ok()).collect()
});

/// The first app whose pattern fits one of the answer's values.
pub(super) fn find(
    port: u16,
    path: &str,
    title: Option<&str>,
    headers: &[(String, &str)],
) -> Option<&'static str> {
    let fits = |from: Reads, pattern: &Regex| {
        let header = match from {
            Title => return title.is_some_and(|title| pattern.is_match(title)),
            Cookie => "set-cookie",
            Server => "server",
            SignIn => "www-authenticate",
            Header(name) => name,
        };
        headers
            .iter()
            .any(|(name, value)| name == header && pattern.is_match(value))
    };
    PRINTS
        .iter()
        .zip(COMPILED.iter())
        .filter(|((_, ports, at, _, _), _)| *at == path && ports.contains(&port))
        .find(|((_, _, _, from, _), pattern)| pattern.as_ref().is_some_and(|p| fits(*from, p)))
        .map(|((app, ..), _)| *app)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn every_pattern_compiles_and_asks_a_plain_address() {
        assert!(COMPILED.iter().all(Option::is_some));
        for (app, ports, path, reads, pattern) in PRINTS {
            if let Header(name) = reads {
                assert_eq!(*name, name.to_ascii_lowercase(), "{app}");
            } else {
                assert!(!pattern.is_empty(), "{app}: any answer would fit");
            }
            assert!(!ports.is_empty() && path.starts_with('/'), "{app}");
            assert!(!path.contains(' ') && path.is_ascii(), "{app}");
        }
    }

    /// Recog's own examples, and what the apps answered on 2026-12-21.
    #[test]
    fn known_answers_name_their_app() {
        let title = |port, path, title| find(port, path, Some(title), &[]);
        let header = |port, name: &str, value| find(port, "/", None, &[(name.into(), value)]);
        assert_eq!(title(8080, "/", "Login - Adminer"), Some("Adminer"));
        assert_eq!(title(8983, "/solr/", "Solr Admin"), Some("Apache Solr"));
        assert_eq!(title(8888, "/login", "Jupyter Server"), Some("Jupyter"));
        assert_eq!(title(3000, "/", "Metabase"), Some("Metabase"));
        assert_eq!(title(80, "/", "phpMyAdmin"), Some("phpMyAdmin"));
        assert_eq!(
            title(80, "/", "192.0.2.1:80 / 192.0.2.2 | phpMyAdmin 4.8.3"),
            Some("phpMyAdmin")
        );
        assert_eq!(
            title(8081, "/", "Sonatype Nexus Repository"),
            Some("Nexus Repository")
        );
        assert_eq!(
            header(3000, "set-cookie", "i_like_gogs=4043cf68; Path=/"),
            Some("Gogs")
        );
        assert_eq!(header(2812, "server", "monit 5.26.0"), Some("Monit"));
        assert_eq!(
            header(2812, "www-authenticate", "Basic realm=\"monit\""),
            Some("Monit")
        );
        assert_eq!(
            header(80, "www-authenticate", "Digest realm=\"Hikvision\""),
            Some("Hikvision")
        );
        assert_eq!(header(443, "server", "xxxxxxxx-xxxxx"), Some("Fortinet"));
        assert_eq!(
            header(
                80,
                "www-authenticate",
                "Basic realm=\"APC Management Card\""
            ),
            Some("APC")
        );
        assert_eq!(header(8080, "x-jenkins", "2.580.3"), Some("Jenkins"));
        assert_eq!(header(8001, "server", "kong/3.9.5"), Some("Kong"));
        assert_eq!(
            header(9090, "set-cookie", "cockpit=deleted"),
            Some("Cockpit")
        );
        assert_eq!(title(8080, "/dashboard/", "Traefik Proxy"), Some("Traefik"));
        // The right words in the wrong place.
        assert_eq!(header(2812, "x-note", "monit 5.26.0"), None);
        assert_eq!(title(3000, "/", "Metabase or Gogs: which one?"), None);
        assert_eq!(title(443, "/", "VMware"), None);
        assert_eq!(title(81, "/", "Metabase"), None);
    }
}
