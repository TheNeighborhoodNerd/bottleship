//! Network checks from this machine: a short list the machine's owner writes
//! in `GHOSTSHIP_CHECKS` (the host's own setting; Bottleship can neither add
//! nor change a target). Once a minute each one is tried: a TCP port opens, a
//! web address answers, a name resolves. The newest answers go into every
//! reading, so "the app is down" can be told from "Bottleship can't reach it".

use std::sync::Mutex;
use std::time::{Duration, Instant};

use ghostship_proto::{Check, MAX_CHECKS};

/// What one check does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// Open a TCP connection, then close it. Nothing is sent.
    Tcp(String, u16),
    /// A `GET` of an http or https address; any answer under 400 is good.
    Http(String),
    /// Look a name up.
    Dns(String),
}

/// One check: its name and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub name: String,
    pub what: What,
}

/// How long each try may take, and how often the list is run.
const TRY_SECONDS: u64 = 5;
const EVERY_SECONDS: u64 = 60;

/// The newest answers, and how many times in a row each has failed.
static LAST: Mutex<Vec<Check>> = Mutex::new(Vec::new());

fn name_ok(name: &str) -> bool {
    (1..=40).contains(&name.chars().count())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-'))
}

fn host_ok(host: &str) -> bool {
    (1..=253).contains(&host.len())
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
}

/// `GHOSTSHIP_CHECKS`: checks separated by `;`, each `name=tcp:host:port`,
/// `name=http://address`, `name=https://address` or `name=dns:host`. At most
/// [`MAX_CHECKS`]. A bad one stops Ghostship with a message, rather than
/// being quietly left out.
pub fn parse_list(text: &str) -> Result<Vec<Spec>, String> {
    let mut found = Vec::new();
    for item in text.split(';').map(str::trim).filter(|i| !i.is_empty()) {
        let bad = |why: &str| {
            format!(
                "GHOSTSHIP_CHECKS has \"{}\": {why}",
                item.chars().take(60).collect::<String>()
            )
        };
        let (name, what) = item.split_once('=').ok_or_else(|| {
            bad("each check is name=tcp:host:port, name=http://address or name=dns:host")
        })?;
        let name = name.trim();
        if !name_ok(name) {
            return Err(bad(
                "the name is 1 to 40 letters, digits, spaces, dots, dashes or underscores",
            ));
        }
        let what = what.trim();
        let what = if let Some(rest) = what.strip_prefix("tcp:") {
            let (host, port) = rest
                .rsplit_once(':')
                .ok_or_else(|| bad("a TCP check is tcp:host:port"))?;
            let port: u16 = port.parse().map_err(|_| bad("the port isn't a number"))?;
            if port == 0 || !host_ok(host) {
                return Err(bad("a bad host or port"));
            }
            What::Tcp(host.to_string(), port)
        } else if let Some(host) = what.strip_prefix("dns:") {
            if !host_ok(host) || host.contains(':') {
                return Err(bad("a bad host name"));
            }
            What::Dns(host.to_string())
        } else if what.starts_with("http://") || what.starts_with("https://") {
            let uri: hyper::Uri = what.parse().map_err(|_| bad("a bad web address"))?;
            if uri.host().is_none() || uri.authority().is_some_and(|a| a.as_str().contains('@')) {
                return Err(bad("a web address has a host and no sign-in in it"));
            }
            What::Http(what.to_string())
        } else {
            return Err(bad("it starts with tcp:, http://, https:// or dns:"));
        };
        if found.iter().any(|spec: &Spec| spec.name == name) {
            return Err(bad("two checks have the same name"));
        }
        found.push(Spec {
            name: name.to_string(),
            what,
        });
    }
    if found.len() > MAX_CHECKS {
        return Err(format!(
            "GHOSTSHIP_CHECKS has more than {MAX_CHECKS} checks"
        ));
    }
    Ok(found)
}

/// `GHOSTSHIP_HEARTBEAT`: one http or https address (like the ping address a
/// monitoring service gives), or nothing. A bad one stops Ghostship.
pub fn parse_heartbeat(text: &str) -> Result<Option<String>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let uri: hyper::Uri = text
        .parse()
        .map_err(|_| "GHOSTSHIP_HEARTBEAT isn't a web address".to_string())?;
    if !matches!(uri.scheme_str(), Some("http" | "https"))
        || uri.host().is_none()
        || uri.authority().is_some_and(|a| a.as_str().contains('@'))
    {
        return Err(
            "GHOSTSHIP_HEARTBEAT is an http:// or https:// address with a host and no sign-in in it"
                .to_string(),
        );
    }
    Ok(Some(text.to_string()))
}

/// Every five minutes, asks the heartbeat address (if one is set), so an
/// outside monitor can tell this machine has stopped. Whatever it answers is
/// ignored: it only has to be asked.
pub async fn keep_beating(settings: crate::config::Settings) {
    let Some(address) = settings.heartbeat else {
        return;
    };
    let mut every = tokio::time::interval(Duration::from_secs(5 * 60));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let _ = tokio::time::timeout(
            Duration::from_secs(TRY_SECONDS),
            crate::watch::status_of(&address),
        )
        .await;
    }
}

/// The words of a kind, as sent.
fn kind(what: &What) -> &'static str {
    match what {
        What::Tcp(..) => "tcp",
        What::Http(_) => "http",
        What::Dns(_) => "dns",
    }
}

/// Tries one check: whether it worked, and a short note.
async fn attempt(what: &What) -> (bool, String) {
    let work = async {
        match what {
            What::Tcp(host, port) => {
                match tokio::net::TcpStream::connect((host.as_str(), *port)).await {
                    Ok(_) => (true, "open".to_string()),
                    Err(error) => (false, format!("can't connect: {error}")),
                }
            }
            What::Dns(host) => match tokio::net::lookup_host((host.as_str(), 0)).await {
                Ok(mut found) => match found.next() {
                    Some(address) => (true, address.ip().to_string()),
                    None => (false, "no address".to_string()),
                },
                Err(error) => (false, format!("can't resolve: {error}")),
            },
            What::Http(address) => match crate::watch::status_of(address).await {
                Ok(status) => (status < 400, format!("HTTP {status}")),
                Err(why) => (false, why),
            },
        }
    };
    tokio::time::timeout(Duration::from_secs(TRY_SECONDS), work)
        .await
        .unwrap_or((false, "no answer in time".to_string()))
}

/// The detail is short and plain, whatever the network said.
fn tidy(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(100).collect()
}

/// Runs the whole list once, counting failures in a row on top of `before`.
pub async fn run_all(specs: &[Spec], before: &[Check]) -> Vec<Check> {
    let mut results = Vec::with_capacity(specs.len());
    for spec in specs {
        let started = Instant::now();
        let (ok, detail) = attempt(&spec.what).await;
        let millis = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        let earlier = before
            .iter()
            .find(|check| check.name == spec.name)
            .map_or(0, |check| check.failures);
        results.push(Check {
            name: spec.name.clone(),
            kind: kind(&spec.what).to_string(),
            ok,
            millis,
            detail: tidy(&detail),
            failures: if ok { 0 } else { earlier.saturating_add(1) },
        });
    }
    results
}

/// Runs for as long as Ghostship does, apart from its connection.
pub async fn keep_checking(settings: crate::config::Settings) {
    if settings.checks.is_empty() {
        return;
    }
    let mut every = tokio::time::interval(Duration::from_secs(EVERY_SECONDS));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let before = latest();
        let found = run_all(&settings.checks, &before).await;
        if let Ok(mut last) = LAST.lock() {
            *last = found;
        }
    }
}

/// The newest answers (none until the first run is done).
pub fn latest() -> Vec<Check> {
    LAST.lock().map(|last| last.clone()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn the_list_is_read_and_every_mistake_is_refused() {
        let list = parse_list(
            "Web=https://example.com/health; db=tcp:db.local:5432 ;name lookup=dns:example.com",
        )
        .unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[1].what, What::Tcp("db.local".into(), 5432));
        assert_eq!(list[2].what, What::Dns("example.com".into()));
        assert!(parse_list("").unwrap().is_empty());
        for bad in [
            "no equals sign",
            "a=ftp://x",
            "a=tcp:host",
            "a=tcp:host:0",
            "a=tcp:host:99999",
            "a=tcp:ho st:80",
            "a=dns:x:1",
            "a=http://user:pass@host/",
            "=tcp:host:80",
            "a=tcp:host:80;a=tcp:other:80",
            "bad;name=tcp:host:80",
        ] {
            assert!(parse_list(bad).is_err(), "{bad}");
        }
        let many = (0..=MAX_CHECKS)
            .map(|n| format!("c{n}=tcp:host:80"))
            .collect::<Vec<_>>()
            .join(";");
        assert!(parse_list(&many).is_err());
    }

    #[test]
    fn the_heartbeat_is_a_plain_web_address_or_nothing() {
        assert_eq!(parse_heartbeat("  ").unwrap(), None);
        assert_eq!(
            parse_heartbeat("https://hc-ping.com/abc")
                .unwrap()
                .as_deref(),
            Some("https://hc-ping.com/abc")
        );
        for bad in ["ftp://x/", "hc-ping.com", "https://user:pw@x/", "tcp:x:1"] {
            assert!(parse_heartbeat(bad).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn an_open_port_passes_a_closed_one_fails_and_failures_are_counted() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = listener.local_addr().unwrap().port();
        let closed = {
            let spare = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            spare.local_addr().unwrap().port()
        };
        let specs = parse_list(&format!(
            "up=tcp:127.0.0.1:{open};down=tcp:127.0.0.1:{closed};name=dns:localhost"
        ))
        .unwrap();
        let first = run_all(&specs, &[]).await;
        assert!(first[0].ok && first[0].failures == 0, "{first:?}");
        assert!(!first[1].ok && first[1].failures == 1, "{first:?}");
        assert!(first[2].ok, "{first:?}");
        let second = run_all(&specs, &first).await;
        assert_eq!(second[1].failures, 2);
        assert_eq!(second[1].kind, "tcp");
    }
}
