//! The machine and port behind an app tile's address. The checks themselves
//! moved to uptime monitoring (step 40, `crate::uptime`), which also sets the
//! tiles' up/down lights.
//!
//! Also looking up where the addresses of an import lead (#296):
//! [`look_up_all`] asks them together, inside a time limit, so a file with
//! many apps and a slow name server can't run a request out of time. This is
//! an early refusal only: every connection Bottleship makes checks the
//! address again ([`crate::fetch::vet`]) and connects only to what it checked.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::fetch::FetchError;

/// The machine and port an `http://` or `https://` address points at.
pub fn target(address: &str) -> Option<(String, u16)> {
    let lower = address.to_ascii_lowercase();
    let (rest, default_port) = if let Some(rest) = lower.strip_prefix("https://") {
        (rest, 443)
    } else {
        (lower.strip_prefix("http://")?, 80)
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    // `[::1]:8096`: an IPv6 address in brackets, maybe with a port.
    if let Some(inside) = authority.strip_prefix('[') {
        let (host, after) = inside.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(port) => port.parse().ok()?,
            None if after.is_empty() => default_port,
            None => return None,
        };
        return (!host.is_empty()).then(|| (host.to_string(), port));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, default_port),
    };
    // An IPv6 address needs its brackets: `fd00::5:8080` could mean two things.
    (!host.is_empty() && !host.contains(':')).then(|| (host.to_string(), port))
}

/// How long looking up one name may take, waiting for a thread included.
pub const LOOK_UP: Duration = Duration::from_secs(5);
/// How long looking all of an import's names up may take.
pub const LOOK_UPS: Duration = Duration::from_secs(30);
/// How many of an import's names are looked up at once, and how many threads
/// all imports together may have waiting on the system's name lookup.
pub const AT_ONCE: usize = 20;

/// The threads imports may have waiting on the system's name lookup. A
/// lookup can't be cancelled, so each holds its permit until it returns,
/// however long ago it was given up on.
static LOOKUP_THREADS: LazyLock<Arc<Semaphore>> =
    LazyLock::new(|| Arc::new(Semaphore::new(AT_ONCE)));

/// What looking a machine and port up found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookedUp {
    /// Nothing against it: an allowed address, or a name that doesn't
    /// resolve now (reading it will say so).
    Fine,
    /// It leads where Bottleship never connects ([`crate::fetch::forbidden`]).
    Forbidden,
    /// The name wasn't looked up in time. Never said of a host written as a
    /// number, in any form, nor of a protected port (see [`look_up_all`]).
    NotInTime,
}

/// What each machine and port was found to be. Made only by [`look_up_all`],
/// so having one means the places were asked.
#[derive(Debug, Clone)]
pub struct LookUps(HashMap<(String, u16), LookedUp>);

impl LookUps {
    /// The answer for this machine and port; `None` if it was never asked.
    pub fn of(&self, host: &str, port: u16) -> Option<LookedUp> {
        self.0.get(&(host.to_string(), port)).copied()
    }

    /// How many weren't looked up in time.
    pub fn not_in_time(&self) -> usize {
        self.0
            .values()
            .filter(|answer| **answer == LookedUp::NotInTime)
            .count()
    }
}

/// The host as an IP address, if Rust reads it as one. Older forms of a
/// number (`127.1`, `0xa9fea9fe`) are not, and go to the system's lookup.
fn number(host: &str) -> Option<IpAddr> {
    host.trim_matches(['[', ']']).parse().ok()
}

/// Whether the host ends like a number but isn't an address Rust reads
/// (`127.1`, `0xa9fea9fe`, `169.254.169.254.`). Resolvers read these
/// differently, so an import refuses them, as
/// [`crate::fetch::upstream_is_protected`] does.
fn older_number(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    number(host).is_none() && crate::fetch::ends_in_a_number(lower.trim_end_matches('.'))
}

/// What a name not looked up in time counts as. On a protected port
/// ([`crate::fetch::protected_ports`]) it is refused: `vet` fails closed
/// there (Caddy's admin), so running out of time must too.
fn unanswered(port: u16, protected: &[u16]) -> LookedUp {
    if protected.contains(&port) {
        LookedUp::Forbidden
    } else {
        LookedUp::NotInTime
    }
}

/// The system's name lookup. Blocks until the system answers or gives up.
fn system_addresses(name: &str, port: u16) -> io::Result<Vec<IpAddr>> {
    Ok((name, port)
        .to_socket_addrs()?
        .map(|found| found.ip())
        .collect())
}

/// Runs a blocking lookup once one of `threads` is free. The permit goes
/// with the thread: giving up on the answer doesn't free it.
async fn on_a_lookup_thread<F>(threads: Arc<Semaphore>, lookup: F) -> io::Result<Vec<IpAddr>>
where
    F: FnOnce() -> io::Result<Vec<IpAddr>> + Send + 'static,
{
    let permit = threads.acquire_owned().await.map_err(io::Error::other)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        lookup()
    })
    .await
    .map_err(io::Error::other)?
}

/// [`crate::fetch::vet`], with names looked up on `threads`. A host written
/// as a number needs no lookup of its own; the only name that can be asked
/// for it is Caddy's, on Caddy's admin port, and that is given up on after
/// `wait` (then `vet`'s own rule applies: the addresses last found, or
/// refused).
async fn vet_for_import(
    threads: Arc<Semaphore>,
    caddy: Option<(&'static str, u16)>,
    wait: Duration,
    host: String,
    port: u16,
) -> Result<Vec<SocketAddr>, FetchError> {
    let is_number = number(&host).is_some();
    crate::fetch::vet_using(&host, port, caddy, |name, port| {
        let threads = Arc::clone(&threads);
        async move {
            if let Some(ip) = number(&name) {
                return Ok(vec![ip]);
            }
            let looking = on_a_lookup_thread(threads, move || system_addresses(&name, port));
            if is_number {
                tokio::time::timeout(wait, looking).await?
            } else {
                looking.await
            }
        }
    })
    .await
}

/// Looks every machine and port up, each once, before anything is saved.
///
/// A host Rust reads as an IP address is judged apart from the names, outside
/// the time limits. Any other form of a number is refused without asking
/// (`older_number`). Names are asked [`AT_ONCE`] at a time, [`LOOK_UP`] each
/// and [`LOOK_UPS`] in all; one not answered by then is
/// [`LookedUp::NotInTime`], or [`LookedUp::Forbidden`] on a protected port.
pub async fn look_up_all(places: Vec<(String, u16)>) -> LookUps {
    look_up_all_with(places, LOOK_UPS, LOOK_UP, AT_ONCE, |host, port| {
        vet_for_import(
            Arc::clone(&LOOKUP_THREADS),
            crate::fetch::caddy_admin(),
            LOOK_UP,
            host,
            port,
        )
    })
    .await
}

/// What `vet`'s answer says about the place.
fn judge(answer: Result<Vec<SocketAddr>, FetchError>) -> LookedUp {
    match answer {
        Err(FetchError::NotAllowed) => LookedUp::Forbidden,
        _ => LookedUp::Fine,
    }
}

/// [`look_up_all`], with the time limits and the judge given.
async fn look_up_all_with<F, Fut>(
    mut places: Vec<(String, u16)>,
    budget: Duration,
    each: Duration,
    at_once: usize,
    vet: F,
) -> LookUps
where
    F: Fn(String, u16) -> Fut,
    Fut: Future<Output = Result<Vec<SocketAddr>, FetchError>> + Send + 'static,
{
    places.sort();
    places.dedup();
    let (numbers, others): (Vec<_>, Vec<_>) = places
        .into_iter()
        .partition(|(host, _)| number(host).is_some());
    let (older, names): (Vec<_>, Vec<_>) =
        others.into_iter().partition(|(host, _)| older_number(host));
    let protected = crate::fetch::protected_ports();
    // Until an answer says otherwise: a number is refused, in any form, and a
    // name isn't in time (refused too on a protected port).
    let mut found: HashMap<(String, u16), LookedUp> = older
        .into_iter()
        .map(|place| (place, LookedUp::Forbidden))
        .collect();
    found.extend(
        names
            .iter()
            .map(|place| (place.clone(), unanswered(place.1, &protected))),
    );
    // Numbers wait for no name server of their own: all at once.
    let mut judging = JoinSet::new();
    for (host, port) in numbers {
        found.insert((host.clone(), port), LookedUp::Forbidden);
        let asked = vet(host.clone(), port);
        judging.spawn(async move { ((host, port), judge(asked.await)) });
    }
    let until = Instant::now() + budget;
    let mut waiting = names.into_iter();
    let mut looking = JoinSet::new();
    loop {
        while looking.len() < at_once.max(1) && Instant::now() < until {
            let Some((host, port)) = waiting.next() else {
                break;
            };
            let asked = tokio::time::timeout(each, vet(host.clone(), port));
            let late = unanswered(port, &protected);
            looking.spawn(async move {
                let answer = asked.await.map_or(late, judge);
                ((host, port), answer)
            });
        }
        match tokio::time::timeout_at(until, looking.join_next()).await {
            Ok(Some(Ok((place, answer)))) => {
                found.insert(place, answer);
            }
            Ok(Some(Err(_))) => {}
            // All answered, or out of time.
            Ok(None) | Err(_) => break,
        }
    }
    // Dropping the set gives up on what still runs.
    drop(looking);
    while let Some(judged) = judging.join_next().await {
        if let Ok((place, answer)) = judged {
            found.insert(place, answer);
        }
    }
    LookUps(found)
}

/// For tests of what uses [`LookUps`]: as if no name server ever answered.
#[cfg(test)]
pub(crate) async fn look_up_all_unanswered(places: Vec<(String, u16)>) -> LookUps {
    let short = Duration::from_millis(20);
    look_up_all_with(places, short, short, AT_ONCE, |host, port| async move {
        if number(&host).is_none() {
            std::future::pending::<()>().await;
        }
        crate::fetch::vet(&host, port).await
    })
    .await
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use std::net::Ipv4Addr;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const SHORT: Duration = Duration::from_millis(200);
    const LONG: Duration = Duration::from_secs(5);

    fn places(names: &[&str]) -> Vec<(String, u16)> {
        names.iter().map(|name| (name.to_string(), 80)).collect()
    }

    /// A pretend look-up: `hangs*` never answers, `bad*` and the metadata
    /// number are forbidden, `gone*` doesn't resolve, the rest are fine.
    async fn pretend(host: String, port: u16) -> Result<Vec<SocketAddr>, FetchError> {
        if host.starts_with("hangs") {
            std::future::pending::<()>().await;
        }
        if host.starts_with("bad") || host == "169.254.169.254" {
            return Err(FetchError::NotAllowed);
        }
        if host.starts_with("gone") {
            return Err(FetchError::Unreachable("no address".into()));
        }
        Ok(vec![SocketAddr::new(
            Ipv4Addr::new(192, 168, 1, 5).into(),
            port,
        )])
    }

    #[tokio::test]
    async fn slow_look_ups_run_together_inside_the_budget() {
        let names: Vec<(String, u16)> = (0..45).map(|n| (format!("app{n}.lan"), 80)).collect();
        // One after another would take 9 seconds: past the budget.
        let looked = look_up_all_with(
            names.clone(),
            LONG,
            LONG,
            AT_ONCE,
            |host, port| async move {
                tokio::time::sleep(SHORT).await;
                pretend(host, port).await
            },
        )
        .await;
        for (host, port) in &names {
            assert_eq!(looked.of(host, *port), Some(LookedUp::Fine), "{host}");
        }
        assert_eq!(looked.not_in_time(), 0);
    }

    #[tokio::test]
    async fn a_look_up_that_never_answers_is_not_in_time_and_the_rest_finish() {
        let looked = look_up_all_with(
            places(&["hangs.lan", "nas.lan", "gone.lan"]),
            LONG,
            SHORT,
            2,
            pretend,
        )
        .await;
        assert_eq!(looked.of("hangs.lan", 80), Some(LookedUp::NotInTime));
        assert_eq!(looked.of("nas.lan", 80), Some(LookedUp::Fine));
        // Doesn't resolve: let through, the read says so later.
        assert_eq!(looked.of("gone.lan", 80), Some(LookedUp::Fine));
        assert_eq!(looked.not_in_time(), 1);
    }

    #[tokio::test]
    async fn a_forbidden_answer_is_found_while_others_hang() {
        let looked = look_up_all_with(
            places(&["hangs1.lan", "hangs2.lan", "bad.lan"]),
            Duration::from_secs(1),
            LONG,
            AT_ONCE,
            pretend,
        )
        .await;
        assert_eq!(looked.of("bad.lan", 80), Some(LookedUp::Forbidden));
        assert_eq!(looked.not_in_time(), 2);
    }

    #[tokio::test]
    async fn the_budget_stops_everything_and_marks_the_rest_not_in_time() {
        let names: Vec<(String, u16)> = (0..10).map(|n| (format!("hangs{n}.lan"), 80)).collect();
        let started = std::time::Instant::now();
        let looked = look_up_all_with(names.clone(), SHORT, LONG * 4, 2, pretend).await;
        assert!(started.elapsed() < LONG, "{:?}", started.elapsed());
        assert_eq!(looked.not_in_time(), 10);
        for (host, port) in &names {
            assert_eq!(looked.of(host, *port), Some(LookedUp::NotInTime), "{host}");
        }
    }

    #[tokio::test]
    async fn plain_numbers_are_judged_even_when_names_use_up_the_budget() {
        let looked = look_up_all_with(
            places(&[
                "hangs1.lan",
                "hangs2.lan",
                "169.254.169.254",
                "192.168.1.5",
                "::1",
            ]),
            SHORT,
            LONG,
            1,
            pretend,
        )
        .await;
        assert_eq!(looked.of("169.254.169.254", 80), Some(LookedUp::Forbidden));
        assert_eq!(looked.of("192.168.1.5", 80), Some(LookedUp::Fine));
        assert_eq!(looked.of("::1", 80), Some(LookedUp::Fine));
        assert_eq!(looked.not_in_time(), 2);
    }

    #[tokio::test]
    async fn no_more_than_at_once_run_at_a_time() {
        let names: Vec<(String, u16)> = (0..12).map(|n| (format!("app{n}.lan"), 80)).collect();
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let (counting, highest) = (Arc::clone(&running), Arc::clone(&most));
        look_up_all_with(names, LONG, LONG, 3, move |host, port| {
            let (running, most) = (Arc::clone(&counting), Arc::clone(&highest));
            async move {
                most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(20)).await;
                running.fetch_sub(1, Ordering::SeqCst);
                pretend(host, port).await
            }
        })
        .await;
        assert_eq!(most.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn each_machine_and_port_is_asked_once() {
        let asked = Arc::new(AtomicUsize::new(0));
        let counting = Arc::clone(&asked);
        let mut twice = places(&["nas.lan", "192.168.104.1", "nas.lan", "192.168.104.1"]);
        twice.push(("nas.lan".to_string(), 8096));
        look_up_all_with(twice, LONG, LONG, AT_ONCE, move |host, port| {
            counting.fetch_add(1, Ordering::SeqCst);
            pretend(host, port)
        })
        .await;
        assert_eq!(asked.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_place_never_asked_has_no_answer() {
        let looked = look_up_all_with(places(&["nas.lan"]), LONG, LONG, 1, pretend).await;
        assert_eq!(looked.of("other.lan", 80), None);
        assert_eq!(looked.of("nas.lan", 81), None);
    }

    #[tokio::test]
    async fn a_forbidden_number_is_refused_without_a_name_server() {
        let looked = look_up_all(vec![
            ("169.254.169.254".to_string(), 80),
            ("fe80::1".to_string(), 80),
            ("127.0.0.1".to_string(), 2019),
            ("192.168.1.5".to_string(), 80),
        ])
        .await;
        assert_eq!(looked.of("169.254.169.254", 80), Some(LookedUp::Forbidden));
        assert_eq!(looked.of("fe80::1", 80), Some(LookedUp::Forbidden));
        assert_eq!(looked.of("127.0.0.1", 2019), Some(LookedUp::Forbidden));
        assert_eq!(looked.of("192.168.1.5", 80), Some(LookedUp::Fine));
    }

    #[tokio::test]
    async fn a_given_up_lookup_keeps_its_thread_permit_until_it_returns() {
        let threads = Arc::new(Semaphore::new(1));
        let (release, held) = std::sync::mpsc::channel::<()>();
        let asking = on_a_lookup_thread(Arc::clone(&threads), move || {
            // Held until released below, however slow the machine.
            let _ = held.recv_timeout(LONG * 12);
            Ok(Vec::new())
        });
        assert!(tokio::time::timeout(SHORT, asking).await.is_err());
        // Given up on, but the system hasn't answered: the thread still counts.
        assert_eq!(threads.available_permits(), 0);
        let next = on_a_lookup_thread(Arc::clone(&threads), || Ok(Vec::new()));
        assert!(tokio::time::timeout(SHORT, next).await.is_err());
        release.send(()).unwrap();
        let after = on_a_lookup_thread(Arc::clone(&threads), || Ok(Vec::new()));
        assert!(tokio::time::timeout(LONG, after).await.unwrap().is_ok());
    }

    #[tokio::test]
    async fn a_number_is_answered_with_every_lookup_thread_busy() {
        let none = || Arc::new(Semaphore::new(0));
        let judge =
            |host: &str, port, caddy| vet_for_import(none(), caddy, SHORT, host.to_string(), port);
        let metadata = tokio::time::timeout(LONG, judge("169.254.169.254", 80, None)).await;
        assert_eq!(metadata.unwrap(), Err(FetchError::NotAllowed));
        let home = tokio::time::timeout(LONG, judge("192.168.1.5", 80, None)).await;
        assert!(home.unwrap().is_ok());
        // On Caddy's admin port Caddy's own name is asked too: it is given
        // up on, and the number is still answered.
        let caddys = judge("192.168.1.5", 2019, Some(("caddy.invalid", 2019)));
        assert!(tokio::time::timeout(LONG, caddys).await.is_ok());
        // A name waits for a thread.
        let name = tokio::time::timeout(SHORT, judge("nas.lan", 80, None)).await;
        assert!(name.is_err());
    }

    /// Number forms Rust doesn't read: the system's lookup would.
    const OLDER_NUMBERS: [&str; 8] = [
        "0xa9fea9fe",
        "0x7f.1",
        "127.1",
        "2130706433",
        "127.000.0.1",
        "0251.0376.0251.0376",
        "127.1.",
        "169.254.169.254.",
    ];

    #[tokio::test]
    async fn a_protected_port_not_looked_up_in_time_is_forbidden() {
        // Caddy reached by name, and its name never looked up: `vet` would
        // refuse this port, so running out of time must too.
        let busy = Arc::new(Semaphore::new(0));
        let looked = look_up_all_with(
            vec![("proxy.lan".to_string(), 2019), ("nas.lan".to_string(), 80)],
            LONG,
            SHORT,
            AT_ONCE,
            move |host, port| {
                let caddy = Some(("caddy.invalid", 2019));
                vet_for_import(Arc::clone(&busy), caddy, SHORT, host, port)
            },
        )
        .await;
        assert_eq!(looked.of("proxy.lan", 2019), Some(LookedUp::Forbidden));
        // An ordinary name on an ordinary port: let through, and said so.
        assert_eq!(looked.of("nas.lan", 80), Some(LookedUp::NotInTime));
        assert_eq!(looked.not_in_time(), 1);
    }

    #[tokio::test]
    async fn a_protected_port_never_asked_in_the_budget_is_forbidden() {
        let places = vec![
            ("hangs.lan".to_string(), 80),
            ("last.lan".to_string(), 2019),
            ("later.lan".to_string(), 80),
        ];
        let looked = look_up_all_with(places, SHORT, LONG, 1, pretend).await;
        assert_eq!(looked.of("last.lan", 2019), Some(LookedUp::Forbidden));
        assert_eq!(looked.of("later.lan", 80), Some(LookedUp::NotInTime));
    }

    #[tokio::test]
    async fn older_number_forms_are_refused_with_every_lookup_thread_busy() {
        let busy = Arc::new(Semaphore::new(0));
        let looked = look_up_all_with(
            places(&OLDER_NUMBERS),
            SHORT,
            SHORT,
            AT_ONCE,
            move |host, port| vet_for_import(Arc::clone(&busy), None, SHORT, host, port),
        )
        .await;
        for host in OLDER_NUMBERS {
            assert_eq!(looked.of(host, 80), Some(LookedUp::Forbidden), "{host}");
        }
        assert_eq!(looked.not_in_time(), 0);
    }

    #[tokio::test]
    async fn names_with_numbers_in_them_are_still_names() {
        let names = ["server-2", "10.lan", "nas.lan.", "box0x1.lan", "app.0y"];
        let looked = look_up_all_with(places(&names), LONG, LONG, AT_ONCE, pretend).await;
        for host in names {
            assert_eq!(looked.of(host, 80), Some(LookedUp::Fine), "{host}");
        }
    }

    #[test]
    fn addresses_become_a_machine_and_a_port() {
        let pair = |host: &str, port| Some((host.to_string(), port));
        assert_eq!(
            target("http://jellyfin.lan:8096/web"),
            pair("jellyfin.lan", 8096)
        );
        assert_eq!(
            target("https://Cloud.Example.com"),
            pair("cloud.example.com", 443)
        );
        assert_eq!(target("http://192.168.1.5?x=1"), pair("192.168.1.5", 80));
        assert_eq!(target("http://[::1]:8080/"), pair("::1", 8080));
        assert_eq!(target("http://[fe80::1]"), pair("fe80::1", 80));
        for bad in [
            "ftp://x",
            "http://",
            "http://host:port",
            "http://u@host",
            "http://[::1",
            "http://:80",
            "http://[]",
            "http://[]:80",
            "http://fd00::5:8080",
            "http://::1",
        ] {
            assert_eq!(target(bad), None, "{bad}");
        }
    }
}
