//! Self-tests (step 28, `f106`): once a day while online, after Bottleship's
//! settings are sent to Caddy, and when an admin presses "Check now".
//!
//! 1. **Through my Caddy:** Bottleship asks its own domain for a one-time
//!    address, sending a forged visitor address, scheme and key, the way a
//!    stranger would. Caddy must replace all three: the request must arrive
//!    with Caddy's key and an address that isn't the forged one.
//! 2. **Every app behind the sign-in is shut without one:** asked with no
//!    cookie, each must send the visitor to Bottleship's sign-in (or refuse),
//!    never show the app.
//! 3. **Bottleship and each website answer** over https with a good
//!    certificate.
//! 4. **Caddy's running setup** still holds Bottleship's current key and the
//!    line that strips a visitor's own signature header, so nobody changed it
//!    behind Bottleship's back.
//!
//! These start on the server, so they may never leave the house: they prove
//! Caddy's side, not how the internet sees Bottleship. The outside check
//! (a phone on mobile data) stays the proof for "home".

use std::net::IpAddr;
use std::time::Duration;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{CONNECTION, HOST, LOCATION, USER_AGENT};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{Caddy, DOMAIN_SETTING, KEY_SETTING, admin, read, write};
use crate::auth::AuthError;
use crate::net::Scheme;

/// Where the one-time request of test 1 arrives.
pub const PROBE_PREFIX: &str = "/.bottleship/self-test/";
/// The forged visitor address test 1 sends. From the documentation range, so
/// it is never anyone's.
pub const FORGED_ADDRESS: &str = "198.51.100.66";
/// Every self-test request carries the run's own random marker here, so
/// Bottleship doesn't take it for a visitor (recent visits, "the proxy
/// reported itself"). Only believed while that run lasts.
pub const MARKER_HEADER: &str = "x-bottleship-self-test";
const FORGED_KEY: &str = "not-the-key";
/// The headers Bottleship reads from Traefik, made up too.
const FORGED_FOR_TRAEFIK: &[(&str, &str)] = &[
    ("x-real-ip", FORGED_ADDRESS),
    ("x-forwarded-proto", "http"),
    (crate::net::PROXY_HEADER, "caddy"),
];
/// How long one request may take.
const WAIT: Duration = Duration::from_secs(15);
/// How long a probe's code works.
const PROBE_SECONDS: i64 = 60;
/// Daily.
pub const EVERY_SECONDS: i64 = 24 * 60 * 60;
const REPORT_SETTING: &str = "edge_self_test";
const MAX_ANSWER: usize = 64 * 1024;

/// One test's subject.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    ThroughCaddy,
    AppShut,
    Answers,
    CaddySetup,
    /// Traefik's own answers about what it runs, when it is the proxy.
    TraefikSetup,
}

/// How one test went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Passed,
    /// Caddy let a forged address, key or scheme through.
    ForgedGotThrough,
    /// The request never reached Bottleship (or not through Caddy).
    NeverArrived,
    /// The app answered without Bottleship's sign-in.
    AppOpen,
    /// No answer, or no good certificate.
    NoAnswer,
    /// Caddy is running a setup without Bottleship's current parts.
    SetupChanged,
    /// Caddy's admin API couldn't be asked.
    CaddyUnreachable,
    /// Traefik's API couldn't be asked.
    TraefikUnreachable,
    /// Someone else's router could answer for the address, past the sign-in.
    OtherRouter,
    /// An entry point takes a visitor's word for their address.
    BelievesVisitors,
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub check: Check,
    /// The address tested (empty for Caddy's setup).
    pub subject: String,
    pub verdict: Verdict,
    /// What came back, for the curious (a status, an error).
    pub detail: String,
}

/// The last run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub at: i64,
    pub lines: Vec<Line>,
}

impl Report {
    pub fn failed(&self) -> bool {
        self.lines
            .iter()
            .any(|line| line.verdict != Verdict::Passed)
    }
}

/// Test 1's one-time request, waiting to arrive.
#[derive(Debug, Default)]
pub struct Probe {
    code: String,
    made_at: i64,
    arrived: Option<(IpAddr, Scheme)>,
}

impl Caddy {
    /// The last report, if any.
    pub async fn self_test_report(&self) -> Result<Option<Report>, AuthError> {
        self.read(|db| {
            Ok(read(db, REPORT_SETTING)?.and_then(|text| serde_json::from_str(&text).ok()))
        })
        .await
    }

    /// A one-time code for test 1's request, replacing any before it.
    pub fn new_probe(&self, now: i64) -> Option<String> {
        let code = super::new_key()?;
        let mut probe = self.probe.lock().ok()?;
        *probe = Probe {
            code: code.clone(),
            made_at: now,
            arrived: None,
        };
        Some(code)
    }

    /// Test 1's request arrived (through the arrival check, so through
    /// Caddy). True if the code was the one waiting.
    pub fn probe_arrived(&self, code: &str, visitor: IpAddr, scheme: Scheme, now: i64) -> bool {
        let Ok(mut probe) = self.probe.lock() else {
            return false;
        };
        let matches: bool = !probe.code.is_empty()
            && now - probe.made_at <= PROBE_SECONDS
            && subtle::ConstantTimeEq::ct_eq(code.as_bytes(), probe.code.as_bytes()).into();
        if matches {
            probe.arrived = Some((visitor, scheme));
            // Once only.
            probe.code.clear();
        }
        matches
    }

    /// Runs every test now and keeps the report. Only while online (there is
    /// no domain to test before).
    pub async fn run_self_tests(&self, now: i64) -> Result<Option<Report>, AuthError> {
        self.run_tests(now, None).await
    }

    /// The same, with Traefik in Caddy's place.
    pub async fn run_self_tests_with(
        &self,
        traefik: &crate::traefik::Traefik,
        now: i64,
    ) -> Result<Option<Report>, AuthError> {
        self.run_tests(now, Some(traefik)).await
    }

    async fn run_tests(
        &self,
        now: i64,
        traefik: Option<&crate::traefik::Traefik>,
    ) -> Result<Option<Report>, AuthError> {
        let _one_at_a_time = self.testing.lock().await;
        let facts = self
            .read(|db| {
                let online = read(db, "exposure")?.as_deref() == Some("online");
                let domain = read(db, DOMAIN_SETTING)?;
                let key = read(db, KEY_SETTING)?;
                // With certificates of its own, Caddy is only reached the
                // right way through the tunnel (#632).
                let outside = super::own_certificate(db)?;
                let names = (shut_apps(db)?, websites(db)?);
                Ok((online, domain, key, names, outside))
            })
            .await?;
        let (true, Some(domain), Some(key), (apps, sites), outside) = facts else {
            return Ok(None);
        };
        let Some(marker) = super::new_key() else {
            return Ok(None);
        };
        if let Ok(mut kept) = self.self_test_marker.lock() {
            *kept = Some(marker.clone());
        }
        let mut lines = vec![match traefik {
            None => self.through_caddy(&domain, now, &marker, outside).await,
            Some(_) => {
                self.through_proxy(&domain, now, &marker, outside, FORGED_FOR_TRAEFIK)
                    .await
            }
        }];
        let mut asked = tokio::task::JoinSet::new();
        for app in apps {
            let domain = domain.clone();
            let marker = marker.clone();
            asked.spawn(async move { app_shut(&app, &domain, &marker, outside).await });
        }
        for site in std::iter::once(domain.clone()).chain(sites) {
            let marker = marker.clone();
            asked.spawn(async move { answers(&site, &marker, outside).await });
        }
        let mut more = Vec::new();
        while let Some(done) = asked.join_next().await {
            if let Ok(line) = done {
                more.push(line);
            }
        }
        more.sort_by(|a, b| (a.check as u8, &a.subject).cmp(&(b.check as u8, &b.subject)));
        lines.extend(more);
        match traefik {
            None => lines.push(caddy_setup(&self.paths.admin, &key).await),
            Some(traefik) => lines.extend(traefik.setup_lines(now).await?),
        }
        if let Ok(mut kept) = self.self_test_marker.lock() {
            *kept = None;
        }
        let report = Report { at: now, lines };
        let kept = report.clone();
        self.run(move |db| {
            let text = serde_json::to_string(&kept).unwrap_or_default();
            write(db, REPORT_SETTING, &text)
        })
        .await?;
        Ok(Some(report))
    }

    /// Whether a request carries the running self-test's marker.
    pub fn is_self_test(&self, headers: &axum::http::HeaderMap) -> bool {
        let Some(sent) = crate::net::only_one(headers, MARKER_HEADER) else {
            return false;
        };
        self.self_test_marker.lock().ok().is_some_and(|kept| {
            kept.as_deref().is_some_and(|marker| {
                subtle::ConstantTimeEq::ct_eq(sent.as_bytes(), marker.as_bytes()).into()
            })
        })
    }

    async fn through_caddy(&self, domain: &str, now: i64, marker: &str, outside: bool) -> Line {
        self.through_proxy(domain, now, marker, outside, &[]).await
    }

    async fn through_proxy(
        &self,
        domain: &str,
        now: i64,
        marker: &str,
        outside: bool,
        more: &[(&str, &str)],
    ) -> Line {
        let line = |verdict, detail: String| Line {
            check: Check::ThroughCaddy,
            subject: domain.to_string(),
            verdict,
            detail,
        };
        let Some(code) = self.new_probe(now) else {
            return line(Verdict::NoAnswer, "no random numbers".to_string());
        };
        let asked = https_get(
            domain,
            &format!("{PROBE_PREFIX}{code}"),
            &[
                &[
                    (crate::net::CLIENT_IP_HEADER, FORGED_ADDRESS),
                    (crate::net::PROXY_KEY_HEADER, FORGED_KEY),
                    (crate::net::SCHEME_HEADER, "http"),
                    ("x-forwarded-for", FORGED_ADDRESS),
                    (MARKER_HEADER, marker),
                ],
                more,
            ]
            .concat(),
            outside,
        )
        .await;
        let arrived = self
            .probe
            .lock()
            .ok()
            .and_then(|mut probe| probe.arrived.take());
        match (asked, arrived) {
            (Err(error), _) => line(Verdict::NoAnswer, error),
            (Ok(answer), None) => line(Verdict::NeverArrived, format!("{}", answer.status)),
            (Ok(_), Some((visitor, scheme))) => {
                let forged: Option<IpAddr> = FORGED_ADDRESS.parse().ok();
                if Some(visitor) == forged || scheme != Scheme::Https {
                    line(Verdict::ForgedGotThrough, visitor.to_string())
                } else {
                    line(Verdict::Passed, visitor.to_string())
                }
            }
        }
    }
}

/// Apps behind the gate that aren't open to everyone. One that was only
/// found in Caddy (#515) isn't behind it until an admin says so.
fn shut_apps(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let rows = db
        .prepare("SELECT address FROM apps WHERE visibility != 'everyone' AND found_in_caddy = 0 ORDER BY address")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn websites(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let domain = read(db, DOMAIN_SETTING)?;
    Ok(super::public_websites(db)?
        .into_iter()
        .filter(|site| Some(site) != domain.as_ref())
        .collect())
}

async fn app_shut(address: &str, domain: &str, marker: &str, outside: bool) -> Line {
    let line = |verdict, detail: String| Line {
        check: Check::AppShut,
        subject: address.to_string(),
        verdict,
        detail,
    };
    match https_get(
        address,
        "/",
        &[
            (crate::web::gate::USER_HEADER, "forged-admin"),
            (MARKER_HEADER, marker),
        ],
        outside,
    )
    .await
    {
        Err(error) => line(Verdict::NoAnswer, error),
        Ok(answer) => {
            let to_bottleship = answer
                .location
                .as_deref()
                .is_some_and(|to| to.starts_with(&format!("https://{domain}/")));
            let shut = match answer.status {
                300..=399 => to_bottleship,
                401 | 403 => true,
                _ => false,
            };
            let detail = match &answer.location {
                Some(to) => format!("{} {to}", answer.status),
                None => answer.status.to_string(),
            };
            line(
                if shut {
                    Verdict::Passed
                } else {
                    Verdict::AppOpen
                },
                detail,
            )
        }
    }
}

async fn answers(address: &str, marker: &str, outside: bool) -> Line {
    let line = |verdict, detail: String| Line {
        check: Check::Answers,
        subject: address.to_string(),
        verdict,
        detail,
    };
    match https_get(address, "/", &[(MARKER_HEADER, marker)], outside).await {
        Err(error) => line(Verdict::NoAnswer, error),
        Ok(answer) if answer.status >= 500 => line(Verdict::NoAnswer, answer.status.to_string()),
        Ok(answer) => line(Verdict::Passed, answer.status.to_string()),
    }
}

/// Test 4: the current key and the signature line are in what Caddy runs.
/// (Caddy keeps header names as written, so the JSON holds them as is.)
pub async fn caddy_setup(address: &admin::AdminAddress, key: &str) -> Line {
    let line = |verdict, detail: String| Line {
        check: Check::CaddySetup,
        subject: String::new(),
        verdict,
        detail,
    };
    match admin::running_config(address).await {
        Err(error) => line(Verdict::CaddyUnreachable, error.to_string()),
        Ok(config) => match serde_json::from_str::<serde_json::Value>(&config) {
            Err(_) => line(Verdict::SetupChanged, "unreadable".to_string()),
            Ok(json) => {
                let has_key = config.contains(key);
                let stripped = strips_before_every_gate(&json);
                match (has_key, stripped) {
                    (true, true) => line(Verdict::Passed, String::new()),
                    (false, _) => line(Verdict::SetupChanged, "key".to_string()),
                    (true, false) => line(Verdict::SetupChanged, "strip".to_string()),
                }
            }
        },
    }
}

/// Whether every place Caddy asks Bottleship comes after both strip lines
/// (true when there are none: no app behind the gate).
fn strips_before_every_gate(json: &serde_json::Value) -> bool {
    let mut found = Vec::new();
    gate_routes(json, &mut found);
    found.iter().all(|(before, _)| {
        [
            crate::web::gate::USER_HEADER,
            crate::auth::identity::SIGNATURE_HEADER,
        ]
        .iter()
        .all(|name| {
            before
                .iter()
                .any(|names| names.iter().any(|n| n.eq_ignore_ascii_case(name)))
        })
    })
}

/// In Caddy's JSON, every list of routes that asks Bottleship
/// (`forward_auth`, a `reverse_proxy` with `handle_response`), with the
/// header names deleted by `headers` handlers before it. (`copy_headers`
/// makes deletes of its own inside `handle_response`, so only what comes
/// first counts.)
fn gate_routes(node: &serde_json::Value, found: &mut Vec<(Vec<Vec<String>>, ())>) {
    use serde_json::Value;
    match node {
        Value::Object(map) => {
            if let Some(Value::Array(routes)) = map.get("routes") {
                let mut deleted: Vec<Vec<String>> = Vec::new();
                for handler in routes
                    .iter()
                    .filter_map(|route| route.get("handle").and_then(Value::as_array))
                    .flatten()
                {
                    match handler.get("handler").and_then(Value::as_str) {
                        Some("headers") => {
                            if let Some(names) =
                                handler.pointer("/request/delete").and_then(Value::as_array)
                            {
                                deleted.push(
                                    names
                                        .iter()
                                        .filter_map(Value::as_str)
                                        .map(str::to_string)
                                        .collect(),
                                );
                            }
                        }
                        Some("reverse_proxy") if handler.get("handle_response").is_some() => {
                            found.push((deleted.clone(), ()));
                        }
                        _ => {}
                    }
                }
            }
            for value in map.values() {
                gate_routes(value, found);
            }
        }
        Value::Array(items) => {
            for item in items {
                gate_routes(item, found);
            }
        }
        _ => {}
    }
}

pub(super) struct HttpsAnswer {
    pub(super) status: u16,
    location: Option<String>,
}

/// One https GET to `host`, with a good certificate, following nothing.
///
/// `outside`: to the address the internet knows it by, whatever the home
/// network's own name server says ([`super::outside`]).
pub(super) async fn https_get(
    host: &str,
    path: &str,
    headers: &[(&str, &str)],
    outside: bool,
) -> Result<HttpsAnswer, String> {
    let asked = async {
        let places = if outside {
            super::outside::public_places(host).await?
        } else {
            crate::fetch::vet(host, 443)
                .await
                .map_err(|error| format!("{error:?}"))?
        };
        let tcp = tokio::net::TcpStream::connect(&places[..])
            .await
            .map_err(|error| format!("connect: {error}"))?;
        let config = crate::fetch::https_config()?;
        let name = rustls_pki_types::ServerName::try_from(host.to_string())
            .map_err(|_| "odd name".to_string())?;
        let stream = tokio_rustls::TlsConnector::from(config)
            .connect(name, tcp)
            .await
            .map_err(|error| format!("TLS: {error}"))?;
        let mut request = hyper::Request::builder()
            .method(hyper::Method::GET)
            .uri(path)
            .header(HOST, host)
            .header(CONNECTION, "close")
            .header(
                USER_AGENT,
                format!("Bottleship/{} self-test", crate::VERSION),
            );
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request
            .body(Full::new(Bytes::new()))
            .map_err(|error| error.to_string())?;
        let (status, answer_headers, _) =
            crate::fetch::exchange_with_headers(stream, request, MAX_ANSWER)
                .await
                .map_err(|_| "not an HTTP answer".to_string())?;
        let location = answer_headers
            .get(LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        Ok(HttpsAnswer { status, location })
    };
    tokio::time::timeout(WAIT, asked)
        .await
        .map_err(|_| format!("no answer within {} seconds", WAIT.as_secs()))?
}

/// Once a day while online, for as long as Bottleship runs.
pub async fn keep_testing(caddy: Caddy, traefik: crate::traefik::Traefik) {
    loop {
        tokio::time::sleep(Duration::from_secs(60 * 60)).await;
        let now = crate::web::now();
        let due = match caddy.self_test_report().await {
            Ok(Some(report)) => now - report.at >= EVERY_SECONDS,
            Ok(None) => true,
            Err(_) => false,
        };
        if !due {
            continue;
        }
        let ran = match traefik.is_on().await {
            Ok(true) => caddy.run_self_tests_with(&traefik, now).await,
            _ => caddy.run_self_tests(now).await,
        };
        if let Err(error) = ran {
            eprintln!("Bottleship could not run its self-tests: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    /// The shape Caddy 2.11.9's `caddy adapt` gives Bottleship's gate.
    fn gate(strip: &[&str]) -> serde_json::Value {
        let mut handle: Vec<serde_json::Value> = strip
            .iter()
            .map(|name| serde_json::json!({"handler": "headers", "request": {"delete": [name]}}))
            .collect();
        handle.push(serde_json::json!({"handler": "reverse_proxy"}));
        handle.push(serde_json::json!({"handler": "reverse_proxy", "handle_response": [
            {"routes": [{"handle": [{"handler": "headers", "request": {"delete": ["X-Bottleship-User", "X-Bottleship-User-Signature"]}}]}]}
        ]}));
        serde_json::json!({"apps": {"http": {"servers": {"s": {"routes": [{"handle": [{"handler": "subroute", "routes": [{"handle": handle}]}]}]}}}}})
    }

    fn stripped(json: &serde_json::Value) -> bool {
        let mut found = Vec::new();
        gate_routes(json, &mut found);
        !found.is_empty() && strips_before_every_gate(json)
    }

    #[test]
    fn the_strip_lines_count_only_before_caddy_asks_bottleship() {
        assert!(stripped(&gate(&[
            "X-Bottleship-User",
            "X-Bottleship-User-Signature"
        ])));
        // copy_headers' own deletes, inside handle_response, don't count.
        assert!(!stripped(&gate(&[])));
        assert!(!stripped(&gate(&["X-Bottleship-User"])));
        assert!(!stripped(&gate(&["X-Bottleship-User-Signature"])));
    }
}
