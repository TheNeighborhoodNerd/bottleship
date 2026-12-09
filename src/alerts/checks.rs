//! Daily checks that raise alerts (step 38): certificates and domains
//! running out (`f67`), and backups that quietly stopped (`f75`).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error, SignatureScheme};

use crate::db::Db;
use crate::events::EventKind;

/// Warnings this many days before a certificate runs out.
pub const CERT_DAYS: [u64; 2] = [14, 3];
/// Warnings this many days before a domain runs out.
pub const DOMAIN_DAYS: [i64; 2] = [30, 7];
/// The settings row for asking a domain registry (off unless switched on).
pub const DOMAIN_CHECK_SETTING: &str = "alerts_domain_check";
/// Reads one settings row.
pub const SETTING_QUERY: &str = "SELECT value FROM settings WHERE key = ?1";

/// The activity log's words for the domain switch.
pub fn domain_check_words(on: bool) -> String {
    [DOMAIN_CHECK_SETTING, if on { ": on" } else { ": off" }].concat()
}

/// Switches asking a domain registry on or off.
pub fn set_domain_check(db: &rusqlite::Connection, on: bool) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
        (DOMAIN_CHECK_SETTING, if on { "1" } else { "0" }),
    )?;
    Ok(())
}

/// Checks the certificate a server shows as of a later moment, with rustls's
/// own checker, and lets the handshake finish whatever it finds (nothing is
/// sent over the connection).
#[derive(Debug)]
struct AsOf {
    inner: Arc<rustls::client::WebPkiServerVerifier>,
    later: UnixTime,
    found: Mutex<Option<Result<(), Error>>>,
}

impl ServerCertVerifier for AsOf {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let result = self
            .inner
            .verify_server_cert(end_entity, intermediates, server_name, ocsp, self.later)
            .map(|_| ());
        if let Ok(mut found) = self.found.lock() {
            *found = Some(result);
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

/// What a certificate check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertCheck {
    /// Still good then.
    Fine,
    /// It will have run out by then.
    RunsOut,
    /// Couldn't tell (not reachable, or not a certificate the system
    /// trusts, such as Caddy's own local one, which it renews itself).
    Unknown(String),
}

/// Whether `host`'s certificate (on `port`) will still be good `days` from
/// now. `roots`: the trusted certificates (the system's when `None`).
pub async fn certificate_in(
    host: &str,
    port: u16,
    days: u64,
    roots: Option<rustls::RootCertStore>,
) -> CertCheck {
    // Asked only where fetch's own rules allow, like an app's (#139).
    match crate::fetch::vet(host, port).await {
        Ok(places) => certificate_at(host, port, days, roots, Some(places)).await,
        Err(error) => CertCheck::Unknown(error.to_string()),
    }
}

/// [`certificate_in`] for an app's address (step 49e): asked only at the
/// places fetch's own rules allow, like every other request to an app.
pub async fn app_certificate_in(
    address: &crate::fetch::AppAddress,
    days: u64,
    roots: Option<rustls::RootCertStore>,
) -> CertCheck {
    match crate::fetch::vet(&address.host, address.port).await {
        Ok(places) => certificate_at(&address.host, address.port, days, roots, Some(places)).await,
        Err(error) => CertCheck::Unknown(error.to_string()),
    }
}

/// The https apps uptime watches (step 49e, f138) whose certificates run out
/// within `days` (the far one, then the near one, as for Bottleship's own):
/// a certificate-expiring alert each. A machine with its own certificate
/// (Proxmox, a NAS, a confirmed one) can't be told and is left out, and so
/// are the hosts in `skip` (Bottleship's own, checked already).
pub async fn watched_apps_running_out(
    targets: &[crate::uptime::Target],
    skip: &[String],
    days: [u64; 2],
    roots: impl Fn() -> Option<rustls::RootCertStore>,
) -> Vec<(EventKind, String)> {
    let mut raise = Vec::new();
    let mut asked: Vec<(String, u16)> = Vec::new();
    for target in targets {
        let Some(address) = crate::fetch::AppAddress::parse_connection(&target.address) else {
            continue;
        };
        let place = (address.host.clone(), address.port);
        if !address.secure
            || target.trusted.is_some()
            || skip.contains(&address.host)
            || asked.contains(&place)
        {
            continue;
        }
        asked.push(place);
        let [far, near] = days;
        if app_certificate_in(&address, far, roots()).await == CertCheck::RunsOut {
            let within = if app_certificate_in(&address, near, roots()).await == CertCheck::RunsOut
            {
                near
            } else {
                far
            };
            raise.push((
                EventKind::CertExpiring,
                format!("{} ({}): within {within} days", target.name, address.host),
            ));
        }
    }
    raise
}

async fn certificate_at(
    host: &str,
    port: u16,
    days: u64,
    roots: Option<rustls::RootCertStore>,
    places: Option<Vec<std::net::SocketAddr>>,
) -> CertCheck {
    let roots = match roots {
        Some(roots) => roots,
        None => {
            let mut roots = rustls::RootCertStore::empty();
            roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
            roots
        }
    };
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let Ok(inner) = rustls::client::WebPkiServerVerifier::builder_with_provider(
        Arc::new(roots),
        provider.clone(),
    )
    .build() else {
        return CertCheck::Unknown("no trusted certificates".to_string());
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let verifier = Arc::new(AsOf {
        inner,
        later: UnixTime::since_unix_epoch(now + Duration::from_secs(days * 24 * 60 * 60)),
        found: Mutex::new(None),
    });
    let Ok(config) = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map(|builder| {
            builder
                .dangerous()
                .with_custom_certificate_verifier(verifier.clone())
                .with_no_client_auth()
        })
    else {
        return CertCheck::Unknown("TLS".to_string());
    };
    let Ok(name) = ServerName::try_from(host.to_string()) else {
        return CertCheck::Unknown("name".to_string());
    };
    let connect = async {
        let stream = match &places {
            Some(places) => tokio::net::TcpStream::connect(&places[..]).await,
            None => tokio::net::TcpStream::connect((host, port)).await,
        }
        .map_err(|e| e.to_string())?;
        tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(name, stream)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    match tokio::time::timeout(Duration::from_secs(10), connect).await {
        Err(_) => return CertCheck::Unknown("no answer".to_string()),
        Ok(Err(error)) => return CertCheck::Unknown(error),
        Ok(Ok(())) => {}
    }
    let found = verifier
        .found
        .lock()
        .ok()
        .and_then(|mut found| found.take());
    match found {
        Some(Ok(())) => CertCheck::Fine,
        Some(Err(Error::InvalidCertificate(
            rustls::CertificateError::Expired | rustls::CertificateError::ExpiredContext { .. },
        ))) => CertCheck::RunsOut,
        Some(Err(error)) => CertCheck::Unknown(error.to_string()),
        None => CertCheck::Unknown("no certificate".to_string()),
    }
}

/// The registered domain of an address: the last two labels, or three when
/// the second-last is a short second level like `co.uk` (an approximation
/// without the public suffix list).
pub fn registered_domain(host: &str) -> Option<String> {
    let labels: Vec<&str> = host.trim_end_matches('.').split('.').collect();
    if labels.len() < 2 || labels.iter().any(|label| label.is_empty()) {
        return None;
    }
    let n = labels.len();
    let short_second = labels[n - 1].len() == 2 && labels[n - 2].len() <= 3 && n >= 3;
    let take = if short_second { 3 } else { 2 };
    Some(labels[n - take..].join("."))
}

/// A domain's expiry from an RDAP answer: the `expiration` event's date.
pub fn rdap_expiry(json: &str) -> Option<i64> {
    let parsed: serde_json::Value = serde_json::from_str(json).ok()?;
    parsed
        .get("events")?
        .as_array()?
        .iter()
        .find(|event| event.get("eventAction").and_then(|a| a.as_str()) == Some("expiration"))?
        .get("eventDate")?
        .as_str()?
        .parse::<jiff::Timestamp>()
        .ok()
        .map(|at| at.as_second())
}

/// Asks RDAP (rdap.org, which sends on to the registry) when a domain runs
/// out. Only when the admin switched it on.
pub async fn domain_expiry(domain: &str) -> Option<i64> {
    let first = crate::fetch::AppAddress::parse_connection("https://rdap.org")?;
    let path = ["/domain/", domain].concat();
    let wait = Duration::from_secs(20);
    let answer = crate::fetch::download(&first, &path, &[], 256 * 1024, None, wait)
        .await
        .ok()?;
    let answer = match (answer.status, answer.location.clone()) {
        (301 | 302 | 303 | 307 | 308, Some(location)) => {
            let (scheme, rest) = location.split_once("://")?;
            let host = rest.split(['/', '?']).next()?;
            if scheme != "https" {
                return None;
            }
            // Only to a registry on the internet, on the usual port (#139):
            // never an address at home or on this machine.
            let next = crate::fetch::AppAddress::parse_connection(&["https://", host].concat())?;
            if next.port != 443 {
                return None;
            }
            crate::fetch::download_public(&next, &rest[host.len()..], 256 * 1024, wait)
                .await
                .ok()?
        }
        _ => answer,
    };
    if answer.status != 200 {
        return None;
    }
    rdap_expiry(&String::from_utf8_lossy(&answer.body?))
}

/// The addresses whose certificates are checked: Bottleship's own domain
/// and every website, when Bottleship is online through Caddy.
async fn addresses(db: &Db, domain: Option<String>) -> Vec<String> {
    let mut found: Vec<String> = domain.into_iter().collect();
    if let Ok(sites) = db
        .read(|db| {
            db.prepare("SELECT address FROM sites ORDER BY address")?
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
    {
        found.extend(sites);
    }
    found.sort();
    found.dedup();
    found
}

/// One round of the daily checks.
pub async fn check_once(db: &Db, caddy: &crate::caddy::Caddy, backups: &crate::backup::Backups) {
    let now = jiff::Timestamp::now().as_second();
    let mut raise: Vec<(EventKind, String)> = Vec::new();
    // Certificates, only when online (at home, Caddy's own local ones renew
    // themselves and nothing outside trusts them anyway).
    let online = caddy
        .settings()
        .await
        .ok()
        .and_then(|settings| settings.domain);
    let own = if online.is_some() {
        addresses(db, online.clone()).await
    } else {
        Vec::new()
    };
    for address in &own {
        // 14 days first; only if that fails, 3 (review, 2026-11-18: the
        // 3-day warning was never reached).
        let [far, near] = CERT_DAYS;
        if certificate_in(address, 443, far, None).await == CertCheck::RunsOut {
            let days = if certificate_in(address, 443, near, None).await == CertCheck::RunsOut {
                near
            } else {
                far
            };
            raise.push((
                EventKind::CertExpiring,
                format!("{address}: within {days} days"),
            ));
        }
    }
    // The https apps uptime watches, online or not (step 49e): an app behind
    // its own public certificate runs out like a website does.
    let is_online = online.is_some();
    if let Ok(targets) = db
        .read(move |db| crate::uptime::targets(db, is_online))
        .await
    {
        raise.extend(watched_apps_running_out(&targets, &own, CERT_DAYS, || None).await);
    }
    // Domains, only when switched on.
    let switched_on = db
        .read(|db| {
            rusqlite::OptionalExtension::optional(db.query_row(
                SETTING_QUERY,
                [DOMAIN_CHECK_SETTING],
                |row| row.get::<_, String>(0),
            ))
        })
        .await
        .ok()
        .flatten()
        .is_some_and(|value| value == "1");
    if switched_on
        && let Some(domain) = online.as_deref().and_then(registered_domain)
        && let Some(ends) = domain_expiry(&domain).await
    {
        for days in DOMAIN_DAYS.iter().rev() {
            if ends - now < days * 24 * 60 * 60 {
                raise.push((
                    EventKind::DomainExpiring,
                    format!("{domain}: within {days} days"),
                ));
                break;
            }
        }
    }
    // Backups: scheduled, but nothing good for over two days.
    if let Ok(settings) = backups.settings().await
        && settings.daily
        && settings.last_tried_at.is_some()
    {
        let newest = backups
            .kept()
            .ok()
            .and_then(|kept| kept.iter().map(|k| k.made_at).max());
        if newest.is_none_or(|newest| now - newest > 2 * 24 * 60 * 60) {
            raise.push((EventKind::BackupStale, "scheduled".to_string()));
        }
    }
    if raise.is_empty() {
        return;
    }
    let _ = db
        .call(move |db| {
            for (kind, subject) in &raise {
                crate::events::record(db, *kind, subject, now)?;
            }
            Ok(())
        })
        .await;
}

/// Runs the checks a few minutes after start, then daily.
pub async fn keep_checking(db: Db, caddy: crate::caddy::Caddy, backups: crate::backup::Backups) {
    tokio::time::sleep(Duration::from_secs(5 * 60)).await;
    let mut daily = tokio::time::interval(Duration::from_secs(24 * 60 * 60));
    daily.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        daily.tick().await;
        check_once(&db, &caddy, &backups).await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn the_registered_domain_is_found() {
        assert_eq!(
            registered_domain("bottleship.example.com").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            registered_domain("home.example.co.uk").as_deref(),
            Some("example.co.uk")
        );
        assert_eq!(
            registered_domain("example.org").as_deref(),
            Some("example.org")
        );
        assert_eq!(registered_domain("localhost"), None);
    }

    #[test]
    fn an_rdap_answer_gives_the_expiry() {
        let json = r#"{"events":[{"eventAction":"registration","eventDate":"2020-01-01T00:00:00Z"},
                                 {"eventAction":"expiration","eventDate":"2027-03-04T05:06:07Z"}]}"#;
        assert_eq!(rdap_expiry(json), Some(1_804_136_767));
        assert_eq!(rdap_expiry("{}"), None);
    }
}
