//! Alerts and push notifications (step 38, `s25`, `f65`).
//!
//! Bottleship sends alerts to services people already run, by an
//! Apprise-style address, natively (no Apprise, nothing but Rust in the
//! container):
//!
//! - `ntfy://host/topic`, `ntfys://host/topic`, `ntfys://token@host/topic`
//! - `gotify://host/token`, `gotifys://host/token`
//! - `discord://webhook_id/webhook_token`, or Discord's own
//!   `https://discord.com/api/webhooks/id/token`
//! - `mailto:someone@example.com` (Bottleship's email set-up)
//! - `slack://A/B/C`, or Slack's own `https://hooks.slack.com/services/A/B/C`
//! - `json://host/path`, `jsons://host/path`, `jsons://token@host/path`: any
//!   address that takes a JSON post (a plain webhook)
//!
//! What is alerted comes from Bottleship's events (`crate::events`). The same
//! alert (kind and subject) isn't sent again soon (six hours; a week for
//! certificates and domains running out). App alerts are the exception:
//! every change is told (limited per monitor, see [`monitors`]).

pub mod checks;
pub mod internet;
pub mod monitors;
pub mod morning;
pub mod quiet;
pub mod weekly;

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use crate::auth::GitSealer;
use crate::db::Db;
use crate::events::{Event, EventKind, Events};
use crate::fetch::{self, AppAddress, Request};

/// Where an alert goes. (Its `Debug` leaves out tokens.)
#[derive(Clone, PartialEq, Eq)]
pub enum Destination {
    Ntfy {
        base: String,
        topic: String,
        token: Option<String>,
    },
    Gotify {
        base: String,
        token: String,
    },
    Discord {
        id: String,
        token: String,
    },
    Email {
        to: String,
    },
    /// A Matrix room, through a bot account's access token (#526). Typed as
    /// `matrix://TOKEN@host/!room:server` (`matrixs://` for https).
    Matrix {
        base: String,
        room: String,
        token: String,
    },
    /// A Slack channel's incoming webhook (C6): its three parts.
    Slack {
        path: String,
    },
    /// Any address that takes a JSON post (C6): `{"title", "message", "source"}`,
    /// with an optional bearer token.
    Webhook {
        base: String,
        path: String,
        token: Option<String>,
    },
}

/// A web address's path as typed: plain segments only (no query, no `..`).
fn plain_path(path: &str) -> bool {
    path.len() <= 300
        && path
            .split('/')
            .all(|segment| segment.is_empty() || (segment != ".." && plain(segment, b".~")))
}

/// Slack's three webhook parts, from `A/B/C`.
fn slack_parts(rest: &str) -> Option<Destination> {
    let parts: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    [a, b, c]
        .iter()
        .all(|part| plain(part, b""))
        .then(|| Destination::Slack {
            path: ["/services/", a, "/", b, "/", c].concat(),
        })
}

fn plain(text: &str, also: &[u8]) -> bool {
    !text.is_empty()
        && text.len() <= 200
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || also.contains(&b))
}

/// Plain http only to a place on the home network (a private address or a
/// local name), so a token never crosses the internet unencrypted (review,
/// 2026-11-18).
fn home_or_secure(secure: bool, base: &str) -> bool {
    AppAddress::parse_connection(base)
        .is_some_and(|address| secure || crate::tokens::local_host(&address.host))
}

impl Destination {
    /// Reads an address as people paste it.
    pub fn parse(typed: &str) -> Option<Self> {
        let typed = typed.trim();
        if let Some(to) = typed.strip_prefix("mailto:") {
            return crate::mail::parse_address(to).map(|_| Self::Email { to: to.to_string() });
        }
        if let Some(rest) = typed.strip_prefix("https://hooks.slack.com/services/") {
            return slack_parts(rest);
        }
        if let Some(rest) = typed.strip_prefix("https://discord.com/api/webhooks/") {
            let (id, token) = rest.trim_end_matches('/').split_once('/')?;
            return (plain(id, b"") && plain(token, b"")).then(|| Self::Discord {
                id: id.to_string(),
                token: token.to_string(),
            });
        }
        let (scheme, rest) = typed.split_once("://")?;
        match scheme {
            "discord" => {
                let (id, token) = rest.trim_end_matches('/').split_once('/')?;
                (plain(id, b"") && plain(token, b"")).then(|| Self::Discord {
                    id: id.to_string(),
                    token: token.to_string(),
                })
            }
            "ntfy" | "ntfys" => {
                let secure = scheme == "ntfys";
                let (token, rest) = match rest.split_once('@') {
                    Some((token, rest)) => (Some(token.to_string()), rest),
                    None => (None, rest),
                };
                let (host, topic) = rest.trim_end_matches('/').split_once('/')?;
                let base = [if secure { "https://" } else { "http://" }, host].concat();
                let token_ok = token.as_deref().is_none_or(|token| plain(token, b""));
                (home_or_secure(secure, &base) && plain(topic, b"") && token_ok).then(|| {
                    Self::Ntfy {
                        base,
                        topic: topic.to_string(),
                        token,
                    }
                })
            }
            "gotify" | "gotifys" => {
                let secure = scheme == "gotifys";
                let (host, token) = rest.trim_end_matches('/').rsplit_once('/')?;
                let base = [if secure { "https://" } else { "http://" }, host].concat();
                (home_or_secure(secure, &base) && plain(token, b".")).then(|| Self::Gotify {
                    base,
                    token: token.to_string(),
                })
            }
            "slack" => slack_parts(rest),
            "json" | "jsons" => {
                let secure = scheme == "jsons";
                let (token, rest) = match rest.split_once('@') {
                    Some((token, rest)) => (Some(token.to_string()), rest),
                    None => (None, rest),
                };
                let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
                let base = [if secure { "https://" } else { "http://" }, host].concat();
                let path = ["/", path].concat();
                let token_ok = token.as_deref().is_none_or(|token| plain(token, b"._~"));
                (home_or_secure(secure, &base) && plain_path(&path) && token_ok)
                    .then_some(Self::Webhook { base, path, token })
            }
            "matrix" | "matrixs" => {
                let secure = scheme == "matrixs";
                let (token, rest) = rest.split_once('@')?;
                let (host, room) = rest.trim_end_matches('/').split_once('/')?;
                let base = [if secure { "https://" } else { "http://" }, host].concat();
                // A room's own number only: `!letters:server`. An alias
                // (`#room:server`) can point somewhere else later.
                let room_ok = room.starts_with('!') && plain(room, b"!:.=");
                (home_or_secure(secure, &base) && room_ok && plain(token, b"._=~")).then(|| {
                    Self::Matrix {
                        base,
                        room: room.to_string(),
                        token: token.to_string(),
                    }
                })
            }
            _ => None,
        }
    }

    /// The service's name, as stored.
    pub fn service(&self) -> &'static str {
        match self {
            Self::Ntfy { .. } => "ntfy",
            Self::Gotify { .. } => "gotify",
            Self::Discord { .. } => "discord",
            Self::Email { .. } => "email",
            Self::Matrix { .. } => "matrix",
            Self::Slack { .. } => "slack",
            Self::Webhook { .. } => "webhook",
        }
    }

    /// The address with its secret parts left out, for the page.
    pub fn shown(&self) -> String {
        match self {
            Self::Ntfy { base, topic, .. } => [base.as_str(), "/", topic].concat(),
            Self::Gotify { base, .. } => base.clone(),
            Self::Discord { id, .. } => ["discord: ", id.as_str()].concat(),
            Self::Email { to } => to.clone(),
            Self::Matrix { base, room, .. } => [base.as_str(), "/", room].concat(),
            // The parts after the first are the secret.
            Self::Slack { path } => {
                let team = path
                    .trim_start_matches("/services/")
                    .split('/')
                    .next()
                    .unwrap_or("");
                ["slack: ", team].concat()
            }
            Self::Webhook { base, path, .. } => [base.as_str(), path].concat(),
        }
    }
}

impl std::fmt::Debug for Destination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Destination({} {})", self.service(), self.shown())
    }
}

/// One alert's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub title: String,
    pub message: String,
}

/// The words for an event (English; f08 adds others).
pub fn alert_for(event: &Event) -> Alert {
    let (title, message) = title_and_message(event.kind, &defanged(&event.subject));
    Alert { title, message }
}

/// An alert's title and message: the kind's words and what it is about, or
/// the subject alone when that is the whole message. A new Bottleship has its
/// version in the title ("Bottleship 0.0.7 is out").
pub(crate) fn title_and_message(kind: EventKind, subject: &str) -> (String, String) {
    let (title, words) = words_for(kind);
    if kind == EventKind::NewBottleship
        && let Some((title, rest)) = subject.split_once(". You have ")
    {
        return (title.to_string(), ["You have ", rest].concat());
    }
    let message = if kind.says_it_all() {
        subject.to_string()
    } else {
        [words, "\n\n", SUBJECT_LABEL, subject].concat()
    };
    (title.to_string(), message)
}

/// Whether any place takes a kind. What is off at first and costs work (or
/// asks someone else's service) is only looked for while one does.
pub fn wanted(db: &Connection, kind: EventKind) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM alert_destinations
                         WHERE instr(',' || kinds || ',', ',' || ?1 || ',') > 0)",
        [kind.grant_key()],
        |row| row.get(0),
    )
}

/// For "someone joined": which invite brought them (who made it, and the day)
/// and which apps it gives accounts in. `None` for an account that did not
/// join with an invite. The invite has no name of its own. Kept out of the
/// event itself, so programs hearing `member_joined` still get just the name.
pub fn join_note(db: &Connection, username: &str) -> rusqlite::Result<Option<String>> {
    let found: Option<(i64, Option<String>, String)> = db
        .query_row(
            "SELECT i.id,
                    (SELECT username FROM accounts WHERE id = i.made_by),
                    date(i.made_at, 'unixepoch')
               FROM invite_uses u JOIN invites i ON i.id = u.invite_id
              WHERE u.username = ?1 ORDER BY u.used_at DESC, u.rowid DESC LIMIT 1",
            [username],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((invite, maker, day)) = found else {
        return Ok(None);
    };
    let apps: Vec<String> = db
        .prepare(
            "SELECT c.name FROM invite_apps a JOIN app_connections c ON c.id = a.connection_id
              WHERE a.invite_id = ?1 ORDER BY c.name",
        )?
        .query_map([invite], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let by = maker.map_or(String::new(), |maker| format!(" by {maker}"));
    let apps = if apps.is_empty() {
        "no apps".to_string()
    } else {
        apps.join(", ")
    };
    Ok(Some(format!(
        "Joined with the invite made{by} on {day}. Accounts in: {apps}."
    )))
}

/// An alert's title and message, without its subject.
pub fn words_for(kind: EventKind) -> (&'static str, &'static str) {
    match kind {
        EventKind::CertExpiring => (
            "Certificate running out",
            "This address's HTTPS certificate runs out soon. Caddy normally renews it by itself: check Caddy can reach the internet.",
        ),
        EventKind::DomainExpiring => (
            "Domain running out",
            "This domain's registration runs out soon. Renew it with your registrar.",
        ),
        EventKind::AdminSignIn => (
            "Admin signed in from somewhere new",
            "An admin signed in from an address not seen for them in 90 days. If it wasn't them, change their password and end their sessions.",
        ),
        EventKind::CoAdminAction => (
            "A Co-Admin changed something of yours",
            "A Co-Admin acted on something the Admin made. Co-Admins may do this; if you didn't expect it, ask them, or see Settings, Activity.",
        ),
        EventKind::UpdatePutBack => (
            "App update put back",
            "An app's update failed (it stopped, or failed its health check), so Ghostship put the old version back. Its logs on the host's page may say why.",
        ),
        EventKind::MachineWarning => (
            "Something needs attention on a host",
            "Ghostship's readings show a problem: a disk nearly full, running hot, a container in trouble, or the host not answering. See Host settings.",
        ),
        EventKind::CloudflareAddress => (
            "Home's address changed",
            "Bottleship pointed your Cloudflare records at home's new address.",
        ),
        EventKind::HeartbeatLate => (
            "A job didn't check in",
            "A job that pings a heartbeat didn't in time: it may not have run. Settings, Status checks shows when it last did.",
        ),
        EventKind::HeartbeatFailed => (
            "A job said it failed",
            "A job that pings a heartbeat said it failed. Status, Heartbeats shows its pings.",
        ),
        EventKind::HeartbeatStuck => (
            "A job started and didn't finish",
            "A job that pings a heartbeat said it started and has not finished in the time allowed. Status, Heartbeats shows its pings.",
        ),
        EventKind::HeartbeatBack => (
            "A job checked in again",
            "A late job pinged its heartbeat again.",
        ),
        EventKind::DeviceNew => (
            "A new device joined the network",
            "Your router or controller sees a device it hasn't seen before. If you don't know it, see Network settings.",
        ),
        EventKind::DeviceChanged => (
            "A known device changed its name or maker",
            "A device you marked as known now gives another name or maker. That can be harmless (it was renamed or updated) or a sign of something pretending to be it. See Network settings.",
        ),
        EventKind::DevicePortNew => (
            "A known device opened a new port",
            "The daily service check found a known device answering on a port it didn't answer on before. If you didn't just set something up on it, see Network settings.",
        ),
        EventKind::DeviceGone => (
            "A known device has been away a while",
            "A device you marked as known hasn't been seen on the network for the days you chose on Network settings. It may be off, moved or lost.",
        ),
        EventKind::DeviceCertificate => (
            "A known device's certificate is running out",
            "The daily service check read a certificate on a known device's https port that ends in three weeks or less, in a week or less, or has ended. Bottleship doesn't renew it: the device or the program on it does. See the device on Network settings.",
        ),
        EventKind::DeviceExposed => (
            "A device answers where it shouldn't",
            "The daily service check found a device answering on telnet (which sends passwords with no encryption) or as a Docker or Podman API with no password (which lets whoever connects control that machine). If you didn't set it up on purpose, turn it off or put it behind a password. See Network settings.",
        ),
        EventKind::NumberAlert => (
            "A number needs attention",
            "One of your alert rules started: a widget's number has been past its limit for as long as the rule says. See the widget's History page (Settings, Dashboards).",
        ),
        EventKind::StackPutBack => (
            "Stack update put back",
            "A stack's new version didn't start, so Ghostship put the last version back. See the stack's page.",
        ),
        EventKind::ContainerJobFailed => (
            "A scheduled job failed",
            "Removing unused images or updating in the window didn't work on a host. See Container settings, Scheduled jobs.",
        ),
        EventKind::StackWaiting => (
            "A stack update waits for you",
            "A new version from Git asks for more than the version you approved, or couldn't be checked. Nothing was deployed. See the stack's page.",
        ),
        EventKind::ContainerAlert => (
            "Container alert",
            "One of your container alert rules matched (Settings, Alerts, Container rules).",
        ),
        EventKind::NumberCleared => (
            "A number is back to normal",
            "A widget's number that an alert rule warned about has been back within its limit for as long as the rule says.",
        ),
        EventKind::IntrusionAlert => (
            "Suricata flagged something",
            "Suricata, which watches your network traffic, flagged something at or above the level you chose. It may be harmless: rules are cautious. Settings, Security shows what, from where, and lets you mute a rule or a device.",
        ),
        EventKind::AppOpened => (
            "An app is open without its sign-in",
            "Another router in Traefik serves an address that Bottleship guards, so the app can be reached past the sign-in. Remove that router from Traefik (a label or a settings file). A line below names the address and the router.",
        ),
        EventKind::CameraZone => (
            "A camera saw something",
            "Frigate detected something in a zone you picked. The pictures stay in Frigate: open it to look. To change the zones, edit Frigate in Settings, Apps.",
        ),
        EventKind::SuricataStopped => (
            "Suricata stopped",
            "Suricata hasn't reported for 5 minutes on a host, so nothing on its network is being watched. Check its container on that host.",
        ),
        EventKind::SuricataBack => (
            "Suricata is running again",
            "Suricata reports again on a host that had stopped.",
        ),
        EventKind::ReportNew => (
            "New report",
            "Someone sent a report to the admins. Read it and reply under Settings, Reports.",
        ),
        EventKind::CloudflareProblem => (
            "Cloudflare needs attention",
            "Your Cloudflare records or tunnel need a look. See Settings, Cloudflare.",
        ),
        EventKind::BottleshipDown => (
            "Bottleship isn't answering",
            "The watching host can't reach Bottleship. The ship may be down: check the host it runs on.",
        ),
        EventKind::MachineCleared => (
            "A host's problem cleared",
            "Something Bottleship warned about on a host is back to normal.",
        ),
        EventKind::UpdateBroken => (
            "App update went wrong",
            "An app's update failed and Ghostship couldn't put the old version back. The app may be down: check it on the host's page (its logs may say why).",
        ),
        EventKind::FailedSignIns => (
            "Many wrong passwords",
            "Bottleship stopped wrong passwords from this address, or for this account. Nothing is needed if it was someone mistyping.",
        ),
        EventKind::BackupFailed => (
            "Backup failed",
            "A scheduled backup failed. Settings, Backups says why.",
        ),
        EventKind::BackupStale => (
            "No recent backup",
            "Scheduled backups are on, but there has been no good backup for over two days.",
        ),
        EventKind::BackupFinished => ("Backup finished", "A scheduled backup finished."),
        EventKind::AppDown => ("App not answering", "An app stopped answering."),
        EventKind::AppUp => ("App answering again", "An app answers again."),
        EventKind::AppStillDown => (
            "App still not answering",
            "An app is still not answering. This message comes again every few checks while it stays down.",
        ),
        EventKind::MemberJoined => (
            "Someone joined",
            "Someone made an account. If they used an invite link, a line below says which invite and which apps it gave accounts in.",
        ),
        EventKind::MemberLeft => ("Someone left", "An account was removed."),
        EventKind::MemberExpired => (
            "Someone's access ended",
            "An invite's time ran out, so their account is locked. Give them more time on the People page.",
        ),
        EventKind::EdgeWarning => (
            "Request around Caddy",
            "Bottleship saw a request that didn't come through your Caddy.",
        ),
        // Their subject is the whole message ([`EventKind::says_it_all`]).
        EventKind::SecurityUpdates => ("Security updates waiting", ""),
        EventKind::HostRestarted => ("A host restarted", ""),
        EventKind::NewBottleship => ("A new version of Bottleship is out", ""),
        EventKind::LinkSlowed => ("A link slowed down", ""),
        EventKind::DiskFullSoon => ("A disk is filling up", ""),
        EventKind::AppUpdates => ("App updates waiting", ""),
        EventKind::AppSlow => ("An app is slow", ""),
        EventKind::InternetOut => ("The internet was down", ""),
        EventKind::DeviceOffline => ("A device went offline", ""),
        EventKind::MediaRequest => ("A new request", ""),
        EventKind::WeeklySummary => ("Your week", ""),
    }
}

/// What the subject is labelled with in a message.
pub(crate) const SUBJECT_LABEL: &str = "About: ";

/// A subject made harmless to paste into a message: no links (`://`
/// broken), and Discord's markdown and mentions escaped. Subjects can hold
/// usernames people chose (review, 2026-11-18).
pub fn defanged(subject: &str) -> String {
    let mut out = String::with_capacity(subject.len() + 8);
    for c in subject.replace("://", ":/ /").chars() {
        if "\\*_~`|>[]()#@<".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// [`defanged`]'s backslashes taken out again, for places that show text as it is (all but
/// Discord); its broken links stay broken.
fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && chars
                .peek()
                .is_some_and(|next| "\\*_~`|>[]()#@<".contains(*next))
        {
            continue;
        }
        out.push(c);
    }
    out
}

/// Slack's own escaping: `<` starts a link or a mention (`<!channel>`), so `&`, `<` and `>` are
/// written out.
fn slack_escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The test alert's words.
pub fn test_alert() -> Alert {
    Alert {
        title: "Bottleship test".to_string(),
        message: "This is a test alert from Bottleship. It works.".to_string(),
    }
}

/// How long the same alert isn't sent again.
pub(crate) fn quiet_seconds(kind: EventKind) -> i64 {
    match kind {
        EventKind::CertExpiring | EventKind::DomainExpiring => 7 * 24 * 60 * 60,
        _ => 6 * 60 * 60,
    }
}

/// What a service is sent: its base address, the path, headers, and body.
pub type Outgoing = (String, String, Vec<(String, String)>, String);

/// What a service is sent (email goes through the mail service instead).
pub fn request_for(destination: &Destination, alert: &Alert) -> Option<Outgoing> {
    let plain = unescaped(&alert.message);
    match destination {
        Destination::Ntfy { base, topic, token } => {
            let mut headers = vec![
                ("Title".to_string(), alert.title.clone()),
                ("Tags".to_string(), "bottleship".to_string()),
            ];
            if let Some(token) = token {
                headers.push(("Authorization".to_string(), ["Bearer ", token].concat()));
            }
            Some((base.clone(), ["/", topic.as_str()].concat(), headers, plain))
        }
        Destination::Gotify { base, token } => Some((
            base.clone(),
            "/message".to_string(),
            vec![("X-Gotify-Key".to_string(), token.clone())],
            serde_json::json!({"title": alert.title, "message": plain, "priority": 5}).to_string(),
        )),
        Destination::Discord { id, token } => Some((
            "https://discord.com".to_string(),
            ["/api/webhooks/", id.as_str(), "/", token.as_str()].concat(),
            Vec::new(),
            {
                let content = ["**", alert.title.as_str(), "**\n", alert.message.as_str()].concat();
                // Never pings anyone, whatever a username says.
                serde_json::json!({ "content": content, "allowed_mentions": { "parse": [] } })
                    .to_string()
            },
        )),
        Destination::Slack { path } => Some((
            "https://hooks.slack.com".to_string(),
            path.clone(),
            Vec::new(),
            {
                let text = [
                    "*",
                    &slack_escaped(&alert.title),
                    "*\n",
                    &slack_escaped(&plain),
                ]
                .concat();
                serde_json::json!({ "text": text }).to_string()
            },
        )),
        Destination::Webhook { base, path, token } => Some((
            base.clone(),
            path.clone(),
            token
                .iter()
                .map(|token| ("Authorization".to_string(), ["Bearer ", token].concat()))
                .collect(),
            serde_json::json!({ "title": alert.title, "message": plain, "source": "bottleship" })
                .to_string(),
        )),
        // Matrix is sent by `send_matrix`: it checks the room first.
        Destination::Email { .. } | Destination::Matrix { .. } => None,
    }
}

/// Sends one alert to one destination (three tries). `None` when it went.
pub async fn send(
    destination: &Destination,
    alert: &Alert,
    mail: &crate::mail::Mail,
    tries: u64,
) -> Option<String> {
    if let Destination::Email { to } = destination {
        let subject = ["Bottleship: ", alert.title.as_str()].concat();
        let message = match crate::mail::Message::new(to, &subject, &unescaped(&alert.message)) {
            Ok(message) => message,
            Err(_) => return Some("not an email address".to_string()),
        };
        return match mail.send(message, jiff::Timestamp::now().as_second()).await {
            Ok(()) => None,
            Err(error) => Some(error.to_string()),
        };
    }
    if let Destination::Matrix { base, room, token } = destination {
        return send_matrix(base, room, token, alert, tries).await;
    }
    let Some((base, path, headers, body)) = request_for(destination, alert) else {
        return Some("nothing to send".to_string());
    };
    let Some(address) = AppAddress::parse_connection(&base) else {
        return Some("bad address".to_string());
    };
    let header_refs: Vec<(&str, &str)> = headers
        .iter()
        .map(|(n, v)| (n.as_str(), v.as_str()))
        .collect();
    let mut problem = String::new();
    for attempt in 0..tries.max(1) {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(5 * attempt)).await;
        }
        // ntfy takes the body as the message whatever its type; Gotify and
        // Discord read JSON.
        let request = Request {
            method: "POST",
            path: &path,
            headers: &header_refs,
            json: Some(body.as_str()),
            form: None,
        };
        let answer = fetch::send(&address, &request).await;
        match answer {
            Ok(answer) if (200..300).contains(&answer.status) => return None,
            Ok(answer) => problem = format!("answered {}", answer.status),
            Err(error) => problem = error.to_string(),
        }
    }
    Some(problem)
}

/// Sends an alert to a Matrix room (#526). Alerts are plain text that can't
/// notify the whole room. A room that is encrypted is refused, now and
/// before every send, because Bottleship can't encrypt: the message would
/// arrive unprotected. One transaction number is used for every try, so a
/// retry the server already got is not shown twice.
pub async fn send_matrix(
    base: &str,
    room: &str,
    token: &str,
    alert: &Alert,
    tries: u64,
) -> Option<String> {
    let Some(address) = AppAddress::parse_connection(base) else {
        return Some("bad address".to_string());
    };
    let room_path = crate::web::form::percent_encode(room);
    let bearer = ["Bearer ", token].concat();
    let headers = [("Authorization", bearer.as_str())];
    let say = |status: u16| match status {
        401 => "Matrix refused the token".to_string(),
        403 => "the bot account is not in that room".to_string(),
        429 => "Matrix said to slow down".to_string(),
        other => format!("answered {other}"),
    };
    // Before every send: a room can be encrypted after it was added.
    let state = [
        "/_matrix/client/v3/rooms/",
        &room_path,
        "/state/m.room.encryption",
    ]
    .concat();
    let asked = Request {
        method: "GET",
        path: &state,
        headers: &headers,
        json: None,
        form: None,
    };
    match fetch::send(&address, &asked).await {
        Ok(answer) if answer.status == 200 => {
            return Some(
                "that room is encrypted, and Bottleship cannot encrypt alerts yet: they would arrive unprotected"
                    .to_string(),
            );
        }
        // No encryption set up in this room.
        Ok(answer) if answer.status == 404 => {}
        Ok(answer) => return Some(say(answer.status)),
        Err(error) => return Some(error.to_string()),
    }
    let mut number = [0u8; 12];
    if getrandom::fill(&mut number).is_err() {
        return Some("no random numbers to make a transaction number".to_string());
    }
    let path = [
        "/_matrix/client/v3/rooms/",
        &room_path,
        "/send/m.room.message/bottleship-",
        &crate::auth::hex(&number),
    ]
    .concat();
    // `m.mentions` empty: nobody is mentioned, whatever the words say.
    let words = [alert.title.as_str(), "\n", &unescaped(&alert.message)].concat();
    let body = serde_json::json!({
        "msgtype": "m.text",
        "body": words,
        "m.mentions": {},
    })
    .to_string();
    let mut problem = String::new();
    for attempt in 0..tries.max(1) {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(5 * attempt)).await;
        }
        let request = Request {
            method: "PUT",
            path: &path,
            headers: &headers,
            json: Some(body.as_str()),
            form: None,
        };
        match fetch::send(&address, &request).await {
            Ok(answer) if (200..300).contains(&answer.status) => return None,
            // The room's rules or the token won't change on a retry.
            Ok(answer) if matches!(answer.status, 401 | 403) => return Some(say(answer.status)),
            Ok(answer) => problem = say(answer.status),
            Err(error) => problem = error.to_string(),
        }
    }
    Some(problem)
}

/// A saved destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub id: i64,
    pub service: String,
    pub shown: String,
    pub kinds: Vec<String>,
    pub last_sent_at: Option<i64>,
    pub last_problem: Option<String>,
}

/// The sealing purpose of a destination's address.
pub const SEALED: &str = "alert-destination";

pub fn list(db: &Connection) -> rusqlite::Result<Vec<Saved>> {
    db.prepare(
        "SELECT id, service, shown, kinds, last_sent_at, last_problem
         FROM alert_destinations ORDER BY id",
    )?
    .query_map([], |row| {
        let kinds: String = row.get(3)?;
        Ok(Saved {
            id: row.get(0)?,
            service: row.get(1)?,
            shown: row.get(2)?,
            kinds: kinds
                .split(',')
                .filter(|k| !k.is_empty())
                .map(str::to_string)
                .collect(),
            last_sent_at: row.get(4)?,
            last_problem: row.get(5)?,
        })
    })?
    .collect()
}

/// Saves a destination with the kinds it gets. Gives its number.
pub fn add(
    db: &Connection,
    destination: &Destination,
    kinds: &[EventKind],
    now: i64,
) -> rusqlite::Result<i64> {
    db.execute(
        "INSERT INTO alert_destinations (service, shown, sealed, kinds, made_at)
         VALUES (?1, ?2, x'', ?3, ?4)",
        (
            destination.service(),
            destination.shown(),
            kinds_text(kinds),
            now,
        ),
    )?;
    Ok(db.last_insert_rowid())
}

/// Stores a destination's sealed address (sealed with its number).
pub fn set_sealed(db: &Connection, id: i64, sealed: &[u8]) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE alert_destinations SET sealed = ?1 WHERE id = ?2",
        (sealed, id),
    )?;
    Ok(())
}

/// [`add`] and [`set_sealed`] in one: `typed` is the address as people write
/// it, tokens and all. `false`: it couldn't be sealed, so roll back.
pub fn add_sealed(
    db: &Connection,
    sealer: &GitSealer,
    destination: &Destination,
    typed: &str,
    kinds: &[EventKind],
    now: i64,
) -> rusqlite::Result<bool> {
    let id = add(db, destination, kinds, now)?;
    let Ok(sealed) = sealer.seal(id, SEALED, typed) else {
        return Ok(false);
    };
    set_sealed(db, id, &sealed)?;
    Ok(true)
}

pub fn set_kinds(db: &Connection, id: i64, kinds: &[EventKind]) -> rusqlite::Result<bool> {
    Ok(db.execute(
        "UPDATE alert_destinations SET kinds = ?1 WHERE id = ?2",
        (kinds_text(kinds), id),
    )? == 1)
}

pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    let shown: Option<String> = rusqlite::OptionalExtension::optional(db.query_row(
        "SELECT shown FROM alert_destinations WHERE id = ?1",
        [id],
        |row| row.get(0),
    ))?;
    db.execute("DELETE FROM alert_destinations WHERE id = ?1", [id])?;
    Ok(shown)
}

/// What the activity log calls these.
pub const LOG_SUBJECT: &str = "notifications";

/// What the Admin is told when a Co-Admin changes Notifications (#126).
pub fn co_admin_words(co_admin: &str, words: &str) -> String {
    format!("{co_admin} changed Alerts: {words}")
}

/// The kinds, for the activity log.
pub fn kinds_words(kinds: &[EventKind]) -> String {
    kinds_text(kinds)
}

fn kinds_text(kinds: &[EventKind]) -> String {
    kinds
        .iter()
        .map(|kind| kind.key())
        .collect::<Vec<_>>()
        .join(",")
}

/// A destination's address, opened.
pub fn opened(
    db: &Connection,
    sealer: &GitSealer,
    id: i64,
) -> rusqlite::Result<Option<Destination>> {
    let sealed: Option<Vec<u8>> = rusqlite::OptionalExtension::optional(db.query_row(
        "SELECT sealed FROM alert_destinations WHERE id = ?1",
        [id],
        |row| row.get(0),
    ))?;
    Ok(sealed
        .and_then(|sealed| sealer.open(id, SEALED, &sealed))
        .and_then(|address| Destination::parse(&address)))
}

/// Notes how sending went.
pub fn note(db: &Connection, id: i64, problem: Option<&str>, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE alert_destinations SET last_sent_at = ?1, last_problem = ?2 WHERE id = ?3",
        (now, problem, id),
    )?;
    Ok(())
}

/// What a repeat is judged by: the kind and subject, except "many wrong
/// passwords", judged by kind alone, so many addresses (an IPv6 /48 holds
/// 65,536 /64s) can't each raise one (review, 2026-11-18).
pub(crate) fn repeat_key(event: &Event) -> &str {
    match event.kind {
        EventKind::FailedSignIns => "",
        _ => &event.subject,
    }
}

/// How long "many wrong passwords" stays quiet whatever the address.
pub(crate) const BURST_QUIET: i64 = 60 * 60;

/// Whether this alert was sent lately.
pub fn sent_lately(db: &Connection, event: &Event, now: i64) -> rusqlite::Result<bool> {
    repeats(db, event, event.kind.key(), now)
}

/// Whether an alert counts as a repeat: `alerts_sent` holds a row under
/// `key` (the kind's key, or the inbox's own `inbox:` one) for the same
/// subject within the kind's quiet time.
///
/// An alert that says a problem is over ([`EventKind::ends`]) is a repeat
/// only while no such problem was told for the same subject since it was
/// last told (2026-12-24). A job that was late, came back, and then failed
/// within the quiet time had its failure told (another kind) and its second
/// "back" dropped, so the failure stayed open on the Alerts timeline. It is
/// still at most one "back" for each problem told, and those keep their own
/// quiet time, so a job that keeps flipping can't flood.
pub(crate) fn repeats(
    db: &Connection,
    event: &Event,
    key: &str,
    now: i64,
) -> rusqlite::Result<bool> {
    // Every change of an app is told (U3): a change happens once per flip, so
    // this filter only ever hid real ones. Each monitor is limited to
    // [`monitors::PER_MONITOR_HOUR`] instead.
    if event.kind.is_app_alert() || never_repeat(event.kind) {
        return Ok(false);
    }
    let quiet = match event.kind {
        EventKind::FailedSignIns => BURST_QUIET,
        kind => quiet_seconds(kind),
    };
    let subject = repeat_key(event);
    // The last time this very alert was told, within its quiet time. Rows
    // are only ever added and removed, never changed; the row number breaks
    // a tie within one second.
    let last: Option<(i64, i64)> = rusqlite::OptionalExtension::optional(db.query_row(
        "SELECT at, rowid FROM alerts_sent WHERE kind = ?1 AND subject = ?2 AND at > ?3
         ORDER BY at DESC, rowid DESC LIMIT 1",
        (key, subject, now - quiet),
        |row| Ok((row.get(0)?, row.get(1)?)),
    ))?;
    let Some((told_at, told_row)) = last else {
        return Ok(false);
    };
    // The inbox judges by its own rows, the places by theirs.
    let prefix = key.strip_suffix(event.kind.key()).unwrap_or_default();
    for ended in event.kind.ends() {
        let told_since: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM alerts_sent WHERE kind = ?1 AND subject = ?2
                            AND (at > ?3 OR (at = ?3 AND rowid > ?4)))",
            ([prefix, ended.key()].concat(), subject, told_at, told_row),
            |row| row.get(0),
        )?;
        if told_since {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Kinds not judged as repeats. Machine warnings and number rules are told
/// once per change already (limited per machine, and by each rule's
/// minutes): a problem that comes back after "fixed" is always told.
fn never_repeat(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::MachineWarning
            | EventKind::MachineCleared
            | EventKind::NumberAlert
            // Each rule has its own wait between alerts, and all of them
            // together a limit an hour (`crate::machines::alert_rules`).
            | EventKind::ContainerAlert
            | EventKind::NumberCleared
            // Already one per rule and source an hour, at most 10 an hour
            // in all (`crate::security`); their words don't name the rule.
            | EventKind::IntrusionAlert
            // Already one per zone every 5 minutes, at most 10 an hour in
            // all (`crate::integrations::cameras`).
            | EventKind::CameraZone
            // Each told once by what sees it, and again only when it happens
            // again: a device was back (`crate::network::watched`), a request
            // is another one (`crate::integrations::requests`), a link was
            // faster (`crate::network::speeds`), an app answered as usual (and at
            // most once an hour each, `crate::uptime::slow`).
            | EventKind::AppSlow
            | EventKind::DeviceOffline
            | EventKind::MediaRequest
            | EventKind::LinkSlowed
    )
}

/// Reserves an alert as sent, in the same step that found it wasn't sent
/// lately, so alerts arriving together can't all pass. Gives the row, to
/// let go of if nothing accepted it (so an outage doesn't silence it for a
/// week).
pub fn reserve(db: &Connection, event: &Event, now: i64) -> rusqlite::Result<i64> {
    db.execute(
        "DELETE FROM alerts_sent WHERE at < ?1",
        [now - 8 * 24 * 60 * 60],
    )?;
    db.execute(
        "INSERT INTO alerts_sent (kind, subject, at) VALUES (?1, ?2, ?3)",
        (event.kind.key(), repeat_key(event), now),
    )?;
    Ok(db.last_insert_rowid())
}

/// Lets go of a reservation: nothing accepted the alert.
pub fn release(db: &Connection, row: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM alerts_sent WHERE rowid = ?1", [row])?;
    Ok(())
}

/// Alerts one place gets in an hour; past this, one "quiet for an hour"
/// message, then nothing until the hour is over.
pub const PER_HOUR: i64 = 35;

/// What a destination may be sent now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allowance {
    Send,
    /// The last one this hour (the number is how many that was): say that
    /// more are held back.
    LastThisHour(i64),
    Quiet,
}

/// Of [`PER_HOUR`], kept for sign-in and Co-Admin alerts: a flood of others
/// (one machine that was taken over, say, or Suricata alerts, which a
/// machine can make up) can't crowd them out (#218).
pub const KEPT_FOR_SIGN_INS: i64 = 10;

/// Of [`PER_HOUR`], kept for urgent alerts ([`Event::urgent`]: a host offline,
/// a drive failing). Not part of [`KEPT_FOR_SIGN_INS`]: a machine can make up
/// a failing drive.
pub const KEPT_FOR_URGENT: i64 = 5;

/// How many alerts a place has had this hour when it is full for this one.
fn limit(kind: EventKind, urgent: bool) -> i64 {
    match kind {
        EventKind::AdminSignIn | EventKind::FailedSignIns | EventKind::CoAdminAction => PER_HOUR,
        _ if urgent => PER_HOUR - KEPT_FOR_SIGN_INS,
        _ => PER_HOUR - KEPT_FOR_SIGN_INS - KEPT_FOR_URGENT,
    }
}

/// Counts one alert of `kind` against a destination's hour.
pub fn take_allowance(
    db: &Connection,
    id: i64,
    kind: EventKind,
    urgent: bool,
    now: i64,
) -> rusqlite::Result<Allowance> {
    let (start, count): (i64, i64) = db.query_row(
        "SELECT hour_start, hour_count FROM alert_destinations WHERE id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let (start, count) = if now - start >= 60 * 60 {
        (now, 0)
    } else {
        (start, count)
    };
    let limit = limit(kind, urgent);
    if count >= limit {
        return Ok(Allowance::Quiet);
    }
    db.execute(
        "UPDATE alert_destinations SET hour_start = ?1, hour_count = ?2 WHERE id = ?3",
        (start, count + 1, id),
    )?;
    Ok(if count + 1 == limit {
        Allowance::LastThisHour(limit)
    } else {
        Allowance::Send
    })
}

/// Gives one alert back to a destination's hour: nothing reached it (it
/// couldn't be opened, or every try failed). A dead webhook then doesn't
/// use up the hour, and urgent alerts still get through once it is mended
/// (review of #225). Never below zero, and only into the hour it was
/// counted in (`hour_start`): a slow failure after the hour turned over
/// doesn't take from the new hour (review of the give-back).
pub fn give_back_allowance(db: &Connection, id: i64, hour_start: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE alert_destinations SET hour_count = max(hour_count - 1, 0)
          WHERE id = ?1 AND hour_start = ?2",
        (id, hour_start),
    )?;
    Ok(())
}

/// The start of a destination's current hour (after [`take_allowance`]).
pub fn hour_start(db: &Connection, id: i64) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT hour_start FROM alert_destinations WHERE id = ?1",
        [id],
        |row| row.get(0),
    )
}

/// Where one event goes, once it is judged worth sending.
#[derive(Debug, PartialEq, Eq)]
pub struct Routed {
    /// The places that take it (not yet counted against their hours).
    pub places: Vec<i64>,
    /// The repeat reservation, to let go of if nothing accepts it.
    pub reserved: Option<i64>,
    /// The last app alert about this monitor this hour: say it keeps changing.
    pub keeps_changing: bool,
    /// The monitor and the hour its alert was counted in, to give back when
    /// nothing is delivered.
    pub monitor_hour: Option<(String, i64)>,
}

/// The places that take an event: its kind (an app alert only the ones its
/// monitor chose, when it chose).
fn takers(db: &Connection, event: &Event) -> rusqlite::Result<Vec<i64>> {
    let mut places: Vec<i64> = list(db)?
        .into_iter()
        .filter(|saved| {
            saved
                .kinds
                .iter()
                .any(|kind| kind == event.kind.grant_key())
        })
        .map(|saved| saved.id)
        .collect();
    // A slow app goes where its check's other alerts go.
    if (event.kind.is_app_alert() || event.kind == EventKind::AppSlow)
        && let Some(address) = &event.address
    {
        // Only the places it chose, when it chose: with every one of them
        // deleted, nobody (not everyone).
        if monitors::only_chosen(db, address)? {
            let chosen = monitors::chosen_places(db, address)?;
            places.retain(|id| chosen.contains(id));
        }
    }
    Ok(places)
}

/// Writes the admins' own copy of an event, then plans what is sent, unless
/// quiet hours hold it back: then that is noted, and nothing is reserved or
/// counted, so the same trouble after they end is told as new.
fn note_and_plan(db: &Connection, event: &Event, now: i64) -> rusqlite::Result<Option<Planned>> {
    // Not knowing is no reason to stay silent.
    let quiet = quiet::holds(db, event, now).unwrap_or_else(|error| {
        eprintln!("Bottleship could not read its quiet hours: {error}");
        false
    });
    // One no place would have been sent isn't held back.
    let held = quiet && !takers(db, event)?.is_empty();
    // The admins' own copy first, whatever `plan` decides: it has its own
    // repeat key and never touches a place's allowance.
    let written =
        crate::notifications::note_alert_as(db, event, held, now).unwrap_or_else(|error| {
            eprintln!("Bottleship could not write a notification: {error}");
            true
        });
    if held && written {
        quiet::hold(db, event, now)?;
    }
    if quiet {
        return Ok(None);
    }
    plan(db, event, now)
}

/// Which places an event goes to, and whether it is sent at all: the places
/// that take it ([`takers`]), not a repeat, and for an app alert within its monitor's hour.
/// `None`: nothing to send.
pub fn route(db: &Connection, event: &Event, now: i64) -> rusqlite::Result<Option<Routed>> {
    let places = takers(db, event)?;
    if places.is_empty() || sent_lately(db, event, now)? {
        return Ok(None);
    }
    let mut keeps_changing = false;
    let mut monitor_hour = None;
    if event.kind.is_app_alert()
        && let Some(address) = &event.address
    {
        match monitors::take_hour(db, address, now)? {
            monitors::MonitorAllowance::Quiet => return Ok(None),
            monitors::MonitorAllowance::Last => keeps_changing = true,
            monitors::MonitorAllowance::Send => {}
        }
        monitor_hour = Some((address.clone(), monitors::hour_start(db, address)?));
    }
    // App alerts aren't judged as repeats, so nothing is reserved for them.
    let reserved = if event.kind.is_app_alert() {
        None
    } else {
        Some(reserve(db, event, now)?)
    };
    Ok(Some(Routed {
        places,
        reserved,
        keeps_changing,
        monitor_hour,
    }))
}

/// An event ready to send: where it was routed, and the places that still
/// have room this hour (each with the hour it was counted in).
pub struct Planned {
    pub routed: Routed,
    pub granted: Vec<(i64, Allowance, i64)>,
}

/// [`route`], then counts the alert against each place's hour. When no place
/// has room, its monitor's count is given back (nothing was told), as is the
/// repeat reservation. `None`: nothing to send.
pub fn plan(db: &Connection, event: &Event, now: i64) -> rusqlite::Result<Option<Planned>> {
    let Some(routed) = route(db, event, now)? else {
        return Ok(None);
    };
    let mut granted = Vec::new();
    for &id in &routed.places {
        let allowance = take_allowance(db, id, event.kind, event.urgent, now)?;
        if allowance != Allowance::Quiet {
            granted.push((id, allowance, hour_start(db, id)?));
        }
    }
    if granted.is_empty() {
        if let Some((address, start)) = &routed.monitor_hour {
            monitors::give_back_hour(db, address, *start)?;
        }
        if let Some(reserved) = routed.reserved {
            release(db, reserved)?;
        }
        return Ok(None);
    }
    Ok(Some(Planned { routed, granted }))
}

/// At most this many alerts are being sent at once.
static SENDING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// Sends alerts for events, for as long as Bottleship runs.
pub async fn keep_alerting(events: Events, db: Db, sealer: GitSealer, mail: crate::mail::Mail) {
    let mut heard = events.subscribe_all();
    loop {
        let event = match heard.recv().await {
            Ok(event) => event,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
        };
        let now = jiff::Timestamp::now().as_second();
        let (kept, sealer_for) = (event.clone(), sealer.clone());
        let found = db
            .call(move |db| {
                let Some(planned) = note_and_plan(db, &kept, now)? else {
                    return Ok(None);
                };
                let routed = planned.routed;
                let mut found = Vec::new();
                for (id, allowance, counted_in) in planned.granted {
                    match opened(db, &sealer_for, id)? {
                        Some(destination) => found.push((id, destination, allowance, counted_in)),
                        None => give_back_allowance(db, id, counted_in)?,
                    }
                }
                // Nothing opened: the spawned task below finds nothing sent
                // and gives the monitor's hour back once (not here too).
                Ok(Some((
                    routed.reserved,
                    found,
                    routed.keeps_changing,
                    routed.monitor_hour,
                )))
            })
            .await;
        let Ok(Some((reserved, found, keeps_changing, monitor_hour))) = found else {
            continue;
        };
        let mut alert = alert_for(&event);
        if event.kind == EventKind::MemberJoined {
            let name = event.subject.clone();
            if let Ok(Some(note)) = db.read(move |db| join_note(db, &name)).await {
                alert.message.push('\n');
                alert.message.push_str(&defanged(&note));
            }
        }
        if keeps_changing {
            alert.message.push_str(&monitors::keeps_changing_note());
        }
        let db = db.clone();
        let mail = mail.clone();
        let (told_address, told_kind) = (event.address.clone(), event.kind);
        tokio::spawn(async move {
            let mut any = false;
            for (id, destination, allowance, counted_in) in found {
                let Ok(_turn) = SENDING.acquire().await else {
                    return;
                };
                let mut alert = alert.clone();
                if let Allowance::LastThisHour(limit) = allowance {
                    alert.message.push_str(&quiet_note(limit));
                }
                let problem = send(&destination, &alert, &mail, 3).await;
                any |= problem.is_none();
                let at = jiff::Timestamp::now().as_second();
                let failed = problem.is_some();
                let _ = db
                    .call(move |db| {
                        // Given back first, so a note that can't be written
                        // doesn't keep the place.
                        if failed {
                            give_back_allowance(db, id, counted_in)?;
                        }
                        note(db, id, problem.as_deref(), at)
                    })
                    .await;
            }
            if !any {
                // Nothing was told: the monitor's hour and the repeat
                // reservation are given back.
                let _ = db
                    .call(move |db| {
                        if let Some(reserved) = reserved {
                            release(db, reserved)?;
                        }
                        if let Some((address, start)) = &monitor_hour {
                            monitors::give_back_hour(db, address, *start)?;
                        }
                        Ok(())
                    })
                    .await;
            } else if let (Some(address), true) = (told_address, told_kind.is_app_alert()) {
                let up = told_kind == EventKind::AppUp;
                let _ = db
                    .call(move |db| monitors::set_told(db, &address, up))
                    .await;
            }
        });
    }
}

/// Added to the hour's last alert to a place.
/// Said with the last alert a place gets this hour. `limit` is the share
/// that ran out: all 30 for urgent alerts, 20 for the rest (#218, review
/// of #225: the note said 30 either way).
fn quiet_note(limit: i64) -> String {
    let urgent_room = if limit < PER_HOUR - KEPT_FOR_SIGN_INS {
        " Room is kept for sign-in and Co-Admin alerts, and for a host going offline or a failing drive."
    } else {
        ""
    };
    format!(
        "\n\nThat is {limit} alerts here this hour: more are held back until the hour is over.{urgent_room}"
    )
}

/// Notes an admin's sign-in place; raises "signed in from somewhere new"
/// when they have signed in before, but not from here in 90 days. That admin
/// gets an email of their own as well (0.0.6).
pub fn admin_signed_in(
    db: &Connection,
    account: i64,
    username: &str,
    from: IpAddr,
    now: i64,
) -> rusqlite::Result<()> {
    let place = crate::auth::counted_address(from);
    let known: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM admin_sign_in_places
                        WHERE account_id = ?1 AND place = ?2 AND last_seen > ?3)",
        (account, &place, now - 90 * 24 * 60 * 60),
        |row| row.get(0),
    )?;
    let any: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM admin_sign_in_places WHERE account_id = ?1)",
        [account],
        |row| row.get(0),
    )?;
    db.execute(
        "INSERT INTO admin_sign_in_places (account_id, place, last_seen) VALUES (?1, ?2, ?3)
         ON CONFLICT (account_id, place) DO UPDATE SET last_seen = excluded.last_seen",
        (account, &place, now),
    )?;
    // Places older than 90 days go; the newest always stays, so "has signed
    // in before" survives a long absence (review, 2026-11-18).
    db.execute(
        "DELETE FROM admin_sign_in_places WHERE account_id = ?1 AND last_seen < ?2
           AND place != ?3",
        (account, now - 90 * 24 * 60 * 60, &place),
    )?;
    if any && !known {
        crate::events::record(
            db,
            EventKind::AdminSignIn,
            &[username, " from ", &place].concat(),
            now,
        )?;
        crate::auth::new_place::queue(db, account, now)?;
    }
    Ok(())
}

/// Tells a member that their account was signed in to from somewhere new: in
/// their own bell, nobody else's, and by email when they have a confirmed
/// address and mail is set up. An admin's is [`admin_signed_in`].
pub fn member_signed_in_from_new(db: &Connection, account: i64, now: i64) -> rusqlite::Result<()> {
    let member: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1 AND role = 'member')",
        [account],
        |row| row.get(0),
    )?;
    if member {
        crate::notifications::note_own_sign_in(db, account, now)?;
        crate::auth::new_place::queue(db, account, now)?;
    }
    Ok(())
}

/// A place that takes `kinds` (comma-separated), for other modules' tests.
#[cfg(test)]
pub(crate) fn test_place(db: &Connection, kinds: &str) {
    #![allow(clippy::unwrap_used)]
    db.execute(
        "INSERT INTO alert_destinations (service, shown, sealed, kinds, made_at)
         VALUES ('ntfy', 'x', x'', ?1, 1)",
        [kinds],
    )
    .unwrap();
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn the_new_kinds_are_told_in_their_own_words_alone() {
        let event = |kind, subject: &str| Event {
            kind,
            subject: subject.to_string(),
            at: 1,
            address: None,
            urgent: false,
        };
        let restarted = "storage-box restarted at 03:12. It had been running for 41 days.";
        assert_eq!(
            alert_for(&event(EventKind::HostRestarted, restarted)),
            Alert {
                title: "A host restarted".to_string(),
                message: restarted.to_string(),
            }
        );
        let out = "Bottleship 0.0.7 is out. You have 0.0.6. The release notes are linked on your admin page.";
        assert_eq!(
            alert_for(&event(EventKind::NewBottleship, out)),
            Alert {
                title: "Bottleship 0.0.7 is out".to_string(),
                message: "You have 0.0.6. The release notes are linked on your admin page."
                    .to_string(),
            }
        );
    }

    #[test]
    fn a_sign_in_from_somewhere_new_is_told_to_that_person_alone() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, owner, created_at)
             VALUES (1, 'Sam', 'sam', 'x', 'admin', 1, 1), (2, 'Robin', 'robin', 'x', 'member', 0, 1);",
        )
        .unwrap();
        let count = |sql: &str| -> i64 { db.query_row(sql, [], |row| row.get(0)).unwrap() };
        member_signed_in_from_new(&db, 2, 30).unwrap();
        assert_eq!(count("SELECT COUNT(*) FROM notifications"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM event_outbox"), 0, "no place");
        assert_eq!(count("SELECT account_id FROM sign_in_mail"), 2);
        assert_eq!(
            crate::notifications::unread_count(&db, 2, false).unwrap(),
            1,
            "a member sees it"
        );
        // An admin's is an alert, as before, and an email of their own.
        member_signed_in_from_new(&db, 1, 35).unwrap();
        assert_eq!(count("SELECT COUNT(*) FROM notifications"), 1);
        for (from, now) in [("192.0.2.10", 40), ("203.0.113.50", 50)] {
            admin_signed_in(&db, 1, "Sam", from.parse().unwrap(), now).unwrap();
        }
        assert_eq!(count("SELECT COUNT(*) FROM event_outbox"), 1);
        assert_eq!(
            count("SELECT COUNT(*) FROM sign_in_mail WHERE account_id = 1"),
            1
        );
    }

    #[test]
    fn places_that_hear_of_trouble_get_the_new_kinds() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate_to(&mut db, 244).unwrap();
        for kinds in ["machine_warning,backup_failed", "app_down"] {
            test_place(&db, kinds);
        }
        crate::db::migrate(&mut db).unwrap();
        let kinds: Vec<Vec<String>> = list(&db)
            .unwrap()
            .into_iter()
            .map(|place| place.kinds)
            .collect();
        for key in [
            "security_updates",
            "host_restarted",
            "new_bottleship",
            "disk_full_soon",
        ] {
            assert!(kinds[0].iter().any(|kind| kind == key), "{key}");
        }
        assert_eq!(kinds[1], ["app_down"], "a place for one thing stays so");
        assert!(wanted(&db, EventKind::HostRestarted).unwrap());
        assert!(!wanted(&db, EventKind::LinkSlowed).unwrap());
    }

    /// A made-up Matrix server on this machine: answers each request with
    /// what `answer` says for (method, path, token) and keeps what it got.
    async fn fake_matrix(
        answer: impl Fn(&str, &str, &str) -> u16 + Send + Sync + 'static,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<(String, String, String, String)>>>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let keep = std::sync::Arc::clone(&seen);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut buffer = vec![0u8; 8192];
                let read = stream.read(&mut buffer).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&buffer[..read]).to_string();
                let mut lines = text.split("\r\n");
                let first = lines.next().unwrap_or_default().to_string();
                let mut parts = first.split(' ');
                let (method, path) = (
                    parts.next().unwrap_or_default().to_string(),
                    parts.next().unwrap_or_default().to_string(),
                );
                let token = text
                    .lines()
                    .find_map(|line| line.strip_prefix("authorization: Bearer "))
                    .or_else(|| {
                        text.lines()
                            .find_map(|line| line.strip_prefix("Authorization: Bearer "))
                    })
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let body = text
                    .split("\r\n\r\n")
                    .nth(1)
                    .unwrap_or_default()
                    .to_string();
                let status = answer(&method, &path, &token);
                keep.lock().unwrap().push((method, path, token, body));
                let reply = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: 2\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{{}}"
                );
                let _ = stream.write_all(reply.as_bytes()).await;
            }
        });
        (base, seen)
    }

    const ROOM: &str = "!abc123:example.org";

    fn matrix_alert() -> Alert {
        Alert {
            title: "App down".into(),
            message: ["@room Sonarr stopped. About: ", &defanged("my_app (4K)")].concat(),
        }
    }

    #[test]
    fn a_matrix_room_is_typed_like_the_other_places() {
        let ok = Destination::parse("matrixs://syt_abc.def@matrix.example.org/!abc123:example.org");
        assert_eq!(
            ok,
            Some(Destination::Matrix {
                base: "https://matrix.example.org".into(),
                room: ROOM.into(),
                token: "syt_abc.def".into(),
            })
        );
        let shown = ok.unwrap().shown();
        assert_eq!(shown, "https://matrix.example.org/!abc123:example.org");
        assert!(!shown.contains("syt_"), "the token is never shown");
        // A room's number only, a token, and no plain http over the internet.
        assert_eq!(
            Destination::parse("matrixs://tok@matrix.example.org/#room:example.org"),
            None
        );
        assert_eq!(
            Destination::parse("matrixs://matrix.example.org/!abc:example.org"),
            None
        );
        assert_eq!(
            Destination::parse("matrix://tok@matrix.example.org/!abc:example.org"),
            None
        );
        assert!(Destination::parse("matrix://tok@192.168.1.5:8008/!abc:example.org").is_some());
    }

    #[tokio::test]
    async fn an_alert_reaches_the_room_as_plain_words_that_mention_nobody() {
        let (base, seen) = fake_matrix(|method, path, token| match (method, token) {
            ("GET", "good") if path.contains("m.room.encryption") => 404,
            ("PUT", "good") => 200,
            _ => 401,
        })
        .await;
        assert_eq!(
            send_matrix(&base, ROOM, "good", &matrix_alert(), 1).await,
            None
        );
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2, "one look at the room, one message");
        assert!(
            seen[0].1.contains("%21abc123%3Aexample.org"),
            "{}",
            seen[0].1
        );
        let (method, path, _, body) = &seen[1];
        assert_eq!(method, "PUT");
        assert!(path.contains("/send/m.room.message/bottleship-"), "{path}");
        let sent: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(sent["msgtype"], "m.text");
        assert_eq!(sent["m.mentions"], serde_json::json!({}));
        assert_eq!(
            sent["body"],
            "App down\n@room Sonarr stopped. About: my_app (4K)"
        );
    }

    #[tokio::test]
    async fn the_reason_is_plain_when_matrix_says_no() {
        let (base, _) = fake_matrix(|_, _, token| match token {
            "bad" => 401,
            "outside" => 403,
            _ => 404,
        })
        .await;
        let alert = matrix_alert();
        let said = |why: Option<String>| why.unwrap();
        assert!(
            said(send_matrix(&base, ROOM, "bad", &alert, 1).await).contains("refused the token")
        );
        assert!(
            said(send_matrix(&base, ROOM, "outside", &alert, 1).await).contains("not in that room")
        );
    }

    #[tokio::test]
    async fn an_encrypted_room_is_refused_and_nothing_is_sent() {
        let (base, seen) = fake_matrix(|_, _, _| 200).await;
        let said = send_matrix(&base, ROOM, "tok", &matrix_alert(), 1)
            .await
            .unwrap();
        assert!(said.contains("encrypted"), "{said}");
        assert!(said.contains("unprotected"), "{said}");
        assert_eq!(seen.lock().unwrap().len(), 1, "only the look at the room");
    }

    #[tokio::test]
    async fn slow_down_and_a_server_that_is_off_are_said() {
        let (base, _) = fake_matrix(|method, _, _| if method == "GET" { 404 } else { 429 }).await;
        let said = send_matrix(&base, ROOM, "tok", &matrix_alert(), 1)
            .await
            .unwrap();
        assert!(said.contains("slow down"), "{said}");
        // Nothing listens here.
        let gone = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port())
        };
        assert!(
            send_matrix(&gone, ROOM, "tok", &matrix_alert(), 1)
                .await
                .is_some()
        );
    }

    #[tokio::test]
    async fn a_retry_uses_the_same_transaction_number() {
        let counter = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let count = std::sync::Arc::clone(&counter);
        let (base, seen) = fake_matrix(move |method, _, _| {
            if method == "GET" {
                404
            } else if count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                500
            } else {
                200
            }
        })
        .await;
        assert_eq!(
            send_matrix(&base, ROOM, "tok", &matrix_alert(), 3).await,
            None
        );
        let seen = seen.lock().unwrap();
        let puts: Vec<&String> = seen.iter().filter(|r| r.0 == "PUT").map(|r| &r.1).collect();
        assert_eq!(puts.len(), 2);
        assert_eq!(
            puts[0], puts[1],
            "the server can tell it is the same message"
        );
    }

    #[test]
    fn an_alert_that_reached_nobody_is_given_back() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute(
            "INSERT INTO alert_destinations (service, shown, sealed, kinds, made_at)
             VALUES ('ntfy', 'x', x'', '', 1)",
            [],
        )
        .unwrap();
        let id = db.last_insert_rowid();
        let count = |db: &Connection| -> i64 {
            db.query_row(
                "SELECT hour_count FROM alert_destinations WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap()
        };
        take_allowance(&db, id, EventKind::AppDown, false, 100).unwrap();
        take_allowance(&db, id, EventKind::AppDown, false, 100).unwrap();
        assert_eq!(count(&db), 2);
        let start = hour_start(&db, id).unwrap();
        give_back_allowance(&db, id, start).unwrap();
        assert_eq!(count(&db), 1);
        give_back_allowance(&db, id, start).unwrap();
        give_back_allowance(&db, id, start).unwrap();
        assert_eq!(count(&db), 0, "never below zero");
        // A give-back from an hour that is over doesn't touch the new one.
        take_allowance(&db, id, EventKind::AppDown, false, 100 + 3_600).unwrap();
        assert_eq!(count(&db), 1);
        give_back_allowance(&db, id, start).unwrap();
        assert_eq!(count(&db), 1, "the old hour's give-back is ignored");
    }

    #[test]
    fn the_quiet_note_says_which_share_ran_out() {
        // Review of #225: it said 30 for the 20 that other alerts get.
        let others = quiet_note(limit(EventKind::AppDown, false));
        assert!(others.contains("That is 20 alerts"), "{others}");
        assert!(others.contains("Room is kept"), "{others}");
        let urgent = quiet_note(PER_HOUR);
        assert!(urgent.contains("That is 35 alerts"), "{urgent}");
        assert!(!urgent.contains("Room is kept"), "{urgent}");
    }

    #[test]
    fn intrusion_alerts_cant_take_the_room_kept_for_sign_ins() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let id = add(
            &db,
            &Destination::Email {
                to: "sam@example.com".into(),
            },
            &[],
            1,
        )
        .unwrap();
        let now = 1_000;
        for _ in 0..limit(EventKind::IntrusionAlert, false) {
            let taken = take_allowance(&db, id, EventKind::IntrusionAlert, false, now).unwrap();
            assert_ne!(taken, Allowance::Quiet);
        }
        assert_eq!(
            take_allowance(&db, id, EventKind::IntrusionAlert, false, now).unwrap(),
            Allowance::Quiet,
            "the kept room is not for intrusion alerts"
        );
        for kind in [
            EventKind::AdminSignIn,
            EventKind::FailedSignIns,
            EventKind::CoAdminAction,
        ] {
            assert_ne!(
                take_allowance(&db, id, kind, false, now).unwrap(),
                Allowance::Quiet,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_host_offline_has_room_after_a_flood_and_leaves_the_sign_ins_theirs() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let email = Destination::Email {
            to: "sam@example.com".into(),
        };
        let id = add(&db, &email, &[], 1).unwrap();
        let now = 1_000;
        let sent = |kind, urgent| {
            (0..100)
                .filter(|_| take_allowance(&db, id, kind, urgent, now).unwrap() != Allowance::Quiet)
                .count()
        };
        assert_eq!(sent(EventKind::MachineWarning, false), 20);
        assert_eq!(sent(EventKind::MachineWarning, true), 5);
        assert_eq!(sent(EventKind::AdminSignIn, false), 10);
    }

    #[test]
    fn slack_and_plain_webhooks_are_read_and_sent_as_they_expect() {
        let slack =
            Destination::parse("https://hooks.slack.com/services/T0001/B0002/abcDEF123").unwrap();
        assert_eq!(
            slack,
            Destination::parse("slack://T0001/B0002/abcDEF123").unwrap()
        );
        assert_eq!(
            slack.shown(),
            "slack: T0001",
            "the secret parts aren't shown"
        );
        assert_eq!(slack.service(), "slack");
        let (base, path, headers, body) = request_for(&slack, &test_alert()).unwrap();
        assert_eq!(
            (base.as_str(), path.as_str()),
            ("https://hooks.slack.com", "/services/T0001/B0002/abcDEF123")
        );
        assert!(headers.is_empty());
        assert!(body.contains(r#""text":"*Bottleship test*\n"#), "{body}");
        assert!(Destination::parse("slack://T0001/B0002").is_none());
        assert!(Destination::parse("slack://T0001/B0002/x?y").is_none());

        let hook = Destination::parse("jsons://abc.def@hooks.example.com/alerts/in").unwrap();
        assert_eq!(
            hook.shown(),
            "https://hooks.example.com/alerts/in",
            "no token shown"
        );
        let (base, path, headers, body) = request_for(&hook, &test_alert()).unwrap();
        assert_eq!(
            (base.as_str(), path.as_str()),
            ("https://hooks.example.com", "/alerts/in")
        );
        assert_eq!(
            headers,
            vec![("Authorization".to_string(), "Bearer abc.def".to_string())]
        );
        assert!(body.contains(r#""source":"bottleship""#));
        // Shown as written there: no Discord backslashes, links still broken, and no Slack mention.
        let alert = Alert {
            title: "Container alert".into(),
            message: format!(
                "Matched.\n\n{SUBJECT_LABEL}{}",
                defanged("x (+3 lines) <!channel> https://evil.example a\\b")
            ),
        };
        let (_, _, _, body) = request_for(&hook, &alert).unwrap();
        let sent: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            sent["message"],
            "Matched.\n\nAbout: x (+3 lines) <!channel> https:/ /evil.example a\\b"
        );
        let (_, _, _, body) = request_for(&slack, &alert).unwrap();
        let sent: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            sent["text"],
            "*Container alert*\nMatched.\n\nAbout: x (+3 lines) &lt;!channel&gt; https:/ /evil.example a\\b"
        );
        for place in [
            "ntfys://ntfy.sh/alerts",
            "gotifys://gotify.example.com/AbC.123",
        ] {
            let place = Destination::parse(place).unwrap();
            let (_, _, _, body) = request_for(&place, &alert).unwrap();
            assert!(body.contains("About: x (+3 lines) <!channel>"), "{body}");
        }
        // Plain http only at home; no query strings or climbing paths.
        assert!(Destination::parse("json://hooks.example.com/in").is_none());
        assert!(Destination::parse("json://192.168.1.20:8000/in").is_some());
        assert!(Destination::parse("jsons://hooks.example.com/in?key=1").is_none());
        assert!(Destination::parse("jsons://hooks.example.com/a/../b").is_none());
    }

    #[test]
    fn addresses_are_read_as_people_paste_them() {
        assert_eq!(
            Destination::parse("ntfys://ntfy.sh/bottleship-alerts"),
            Some(Destination::Ntfy {
                base: "https://ntfy.sh".into(),
                topic: "bottleship-alerts".into(),
                token: None
            })
        );
        assert_eq!(
            Destination::parse("ntfy://tk_abc@ntfy.lan:8080/home"),
            Some(Destination::Ntfy {
                base: "http://ntfy.lan:8080".into(),
                topic: "home".into(),
                token: Some("tk_abc".into())
            })
        );
        assert_eq!(
            Destination::parse("gotifys://gotify.example.com/AbC.123"),
            Some(Destination::Gotify {
                base: "https://gotify.example.com".into(),
                token: "AbC.123".into()
            })
        );
        let discord = Some(Destination::Discord {
            id: "123".into(),
            token: "abc-DEF_9".into(),
        });
        assert_eq!(Destination::parse("discord://123/abc-DEF_9"), discord);
        assert_eq!(
            Destination::parse("https://discord.com/api/webhooks/123/abc-DEF_9"),
            discord
        );
        assert_eq!(
            Destination::parse("mailto:sam@example.com"),
            Some(Destination::Email {
                to: "sam@example.com".into()
            })
        );
        for bad in [
            "ntfy://host",
            "gotify://host/",
            "discord://1",
            "mailto:nobody",
            "slack://x/y",
            "ntfy://a b/c",
            "ntfys://host/topic?x=1",
        ] {
            assert!(Destination::parse(bad).is_none(), "{bad}");
        }
        // The page never shows a token.
        assert_eq!(
            Destination::parse("ntfys://secret@ntfy.sh/t")
                .unwrap()
                .shown(),
            "https://ntfy.sh/t"
        );
        assert!(
            !Destination::parse("discord://123/abc")
                .unwrap()
                .shown()
                .contains("abc")
        );
    }

    #[test]
    fn each_service_gets_what_it_expects() {
        let alert = test_alert();
        let (base, path, headers, body) = request_for(
            &Destination::parse("ntfys://tok@ntfy.sh/t").unwrap(),
            &alert,
        )
        .unwrap();
        assert_eq!((base.as_str(), path.as_str()), ("https://ntfy.sh", "/t"));
        assert!(headers.contains(&("Title".into(), "Bottleship test".into())));
        assert!(headers.contains(&("Authorization".into(), "Bearer tok".into())));
        assert!(body.contains("It works"));
        let (_, path, headers, body) =
            request_for(&Destination::parse("gotify://g.lan/KEY").unwrap(), &alert).unwrap();
        assert_eq!(path, "/message");
        assert!(headers.contains(&("X-Gotify-Key".into(), "KEY".into())));
        assert!(body.contains("\"priority\":5"));
        let (base, path, _, body) =
            request_for(&Destination::parse("discord://1/t").unwrap(), &alert).unwrap();
        assert_eq!(
            (base.as_str(), path.as_str()),
            ("https://discord.com", "/api/webhooks/1/t")
        );
        assert!(body.contains("**Bottleship test**"));
        assert!(body.contains("\"allowed_mentions\":{\"parse\":[]}"));
    }

    fn app_db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", "ON").unwrap();
        crate::db::migrate(&mut db).unwrap();
        for address in ["http://a", "http://b", "http://c"] {
            db.execute(
                "INSERT INTO monitors (address, name, seen_at) VALUES (?1, ?1, 1)",
                [address],
            )
            .unwrap();
        }
        db
    }

    fn place(db: &Connection, name: &str, kinds: &[EventKind]) -> i64 {
        add(
            db,
            &Destination::Email {
                to: format!("{name}@example.com"),
            },
            kinds,
            1,
        )
        .unwrap()
    }

    fn app_event(kind: EventKind, address: &str, at: i64) -> Event {
        Event {
            kind,
            subject: address.into(),
            at,
            address: Some(address.into()),
            urgent: false,
        }
    }

    fn places_of(db: &Connection, event: &Event) -> Vec<i64> {
        route(db, event, event.at)
            .unwrap()
            .map(|routed| routed.places)
            .unwrap_or_default()
    }

    #[test]
    fn app_alerts_are_never_judged_as_repeats() {
        let db = app_db();
        let event = app_event(EventKind::AppDown, "http://a", 100);
        assert!(!sent_lately(&db, &event, 100).unwrap());
        reserve(&db, &event, 100).unwrap();
        for kind in [
            EventKind::AppDown,
            EventKind::AppUp,
            EventKind::AppStillDown,
        ] {
            assert!(!sent_lately(&db, &app_event(kind, "http://a", 101), 101).unwrap());
        }
        // Others still are.
        let other = Event {
            kind: EventKind::BackupFailed,
            subject: "x".into(),
            at: 100,
            address: None,
            urgent: false,
        };
        reserve(&db, &other, 100).unwrap();
        assert!(sent_lately(&db, &other, 101).unwrap());
    }

    #[test]
    fn a_back_alert_is_told_again_once_a_problem_was_told_since() {
        use EventKind::{
            HeartbeatBack as Back, HeartbeatFailed as Failed, HeartbeatLate as Late,
            HeartbeatStuck as Stuck,
        };
        let db = app_db();
        let event = |kind: EventKind, subject: &str, at: i64| Event {
            kind,
            subject: subject.into(),
            at,
            address: None,
            urgent: false,
        };
        let tell = |kind: EventKind, at: i64| {
            let told = event(kind, "nightly", at);
            assert!(!sent_lately(&db, &told, at).unwrap(), "{kind:?} at {at}");
            reserve(&db, &told, at).unwrap();
        };
        let dropped =
            |kind: EventKind, at: i64| sent_lately(&db, &event(kind, "nightly", at), at).unwrap();
        tell(Late, 100);
        tell(Back, 200);
        // A job that keeps flipping: a second "late" within the quiet time
        // isn't told, so neither is its "back".
        assert!(dropped(Late, 300));
        assert!(dropped(Back, 400));
        // Then it fails: that is another kind and is told, and so is its end.
        tell(Failed, 500);
        tell(Back, 600);
        assert!(dropped(Back, 700));
        // Another job's problem doesn't open this one's.
        reserve(&db, &event(Stuck, "weekly", 800), 800).unwrap();
        assert!(dropped(Back, 900));
        // Told in the same second, after the "back": the row number decides.
        reserve(&db, &event(Stuck, "nightly", 600), 600).unwrap();
        assert!(!dropped(Back, 900));
        // The inbox judges by its own rows: what the places were told
        // doesn't count there.
        let inbox = ["inbox:", Back.key()].concat();
        let back = event(Back, "nightly", 950);
        assert!(!repeats(&db, &back, &inbox, 950).unwrap());
        let add = |kind: String, at: i64| {
            db.execute(
                "INSERT INTO alerts_sent (kind, subject, at) VALUES (?1, 'nightly', ?2)",
                (kind, at),
            )
            .unwrap();
        };
        add(inbox.clone(), 450);
        assert!(repeats(&db, &back, &inbox, 950).unwrap());
        add(["inbox:", Failed.key()].concat(), 460);
        assert!(!repeats(&db, &back, &inbox, 950).unwrap());
        // Past its quiet time it is told as before.
        let later = 600 + quiet_seconds(Back) + 1;
        assert!(!dropped(Back, later));
        // A kind that ends nothing is judged as it always was.
        tell(EventKind::BackupFailed, 100);
        assert!(dropped(EventKind::BackupFailed, 101));
    }

    #[test]
    fn with_no_choice_every_place_that_takes_app_alerts_hears_it() {
        let db = app_db();
        let one = place(&db, "one", &[EventKind::AppDown, EventKind::AppUp]);
        let two = place(&db, "two", &[EventKind::AppDown]);
        let _none = place(&db, "none", &[EventKind::BackupFailed]);
        assert_eq!(
            places_of(&db, &app_event(EventKind::AppDown, "http://a", 1)),
            [one, two]
        );
        // Only a place ticking app_down gets "still down", and not "up".
        assert_eq!(
            places_of(&db, &app_event(EventKind::AppStillDown, "http://a", 2)),
            [one, two]
        );
        assert_eq!(
            places_of(&db, &app_event(EventKind::AppUp, "http://a", 3)),
            [one]
        );
        let only_down = place(&db, "d", &[EventKind::AppDown]);
        assert!(!places_of(&db, &app_event(EventKind::AppUp, "http://a", 4)).contains(&only_down));
    }

    #[test]
    fn a_chosen_place_only_and_only_if_it_still_takes_app_alerts() {
        let db = app_db();
        let one = place(&db, "one", &[EventKind::AppDown]);
        let two = place(&db, "two", &[EventKind::AppDown]);
        assert!(monitors::set_places(&db, "http://a", &[two]).unwrap());
        assert_eq!(
            places_of(&db, &app_event(EventKind::AppDown, "http://a", 1)),
            [two]
        );
        // The other monitor keeps the default.
        assert_eq!(
            places_of(&db, &app_event(EventKind::AppDown, "http://b", 2)),
            [one, two]
        );
        // The chosen place stops taking app alerts: nothing goes, not even
        // to the others.
        set_kinds(&db, two, &[EventKind::BackupFailed]).unwrap();
        assert!(places_of(&db, &app_event(EventKind::AppDown, "http://a", 3)).is_empty());
        // The default choice clears the rows.
        assert!(monitors::set_places(&db, "http://a", &[]).unwrap());
        assert_eq!(
            places_of(&db, &app_event(EventKind::AppDown, "http://a", 4)),
            [one]
        );
    }

    #[test]
    fn routing_is_by_address_so_a_rename_or_two_of_one_name_dont_mix_choices() {
        let db = app_db();
        let one = place(&db, "one", &[EventKind::AppDown]);
        let two = place(&db, "two", &[EventKind::AppDown]);
        monitors::set_places(&db, "http://a", &[one]).unwrap();
        monitors::set_places(&db, "http://b", &[two]).unwrap();
        // Both are called the same, and one is renamed: the address decides.
        db.execute("UPDATE monitors SET name = 'Same'", []).unwrap();
        let mut event = app_event(EventKind::AppDown, "http://a", 1);
        event.subject = "Same".into();
        assert_eq!(places_of(&db, &event), [one]);
        event.address = Some("http://b".into());
        event.at = 2;
        assert_eq!(places_of(&db, &event), [two]);
        db.execute(
            "UPDATE monitors SET name = 'Renamed' WHERE address = 'http://a'",
            [],
        )
        .unwrap();
        event.address = Some("http://a".into());
        event.subject = "Renamed".into();
        event.at = 3;
        assert_eq!(places_of(&db, &event), [one]);
    }

    #[test]
    fn deleting_a_place_or_a_monitor_deletes_its_rows() {
        let db = app_db();
        let one = place(&db, "one", &[EventKind::AppDown]);
        let two = place(&db, "two", &[EventKind::AppDown]);
        monitors::set_places(&db, "http://a", &[one, two]).unwrap();
        monitors::set_places(&db, "http://b", &[one]).unwrap();
        remove(&db, one).unwrap();
        assert_eq!(monitors::chosen_places(&db, "http://a").unwrap(), [two]);
        assert!(monitors::chosen_places(&db, "http://b").unwrap().is_empty());
        db.execute("DELETE FROM monitors WHERE address = 'http://a'", [])
            .unwrap();
        assert!(monitors::chosen_places(&db, "http://a").unwrap().is_empty());
    }

    #[test]
    fn a_place_that_does_not_exist_is_refused() {
        let db = app_db();
        let one = place(&db, "one", &[EventKind::AppDown]);
        assert!(!monitors::set_places(&db, "http://a", &[one, 9999]).unwrap());
        assert!(monitors::chosen_places(&db, "http://a").unwrap().is_empty());
        assert!(!monitors::set_places(&db, "http://nope", &[one]).unwrap());
    }

    #[test]
    fn a_flapping_monitor_stays_within_six_an_hour_and_machine_alerts_still_go() {
        let db = app_db();
        let id = place(
            &db,
            "one",
            &[
                EventKind::AppDown,
                EventKind::AppUp,
                EventKind::MachineWarning,
            ],
        );
        // Three monitors flap 30 times each: without the per-monitor guard
        // the place's 20 an hour would be used up long before the end.
        let mut gone = std::collections::HashMap::new();
        let mut last = std::collections::HashMap::new();
        for n in 0..30 {
            for address in ["http://a", "http://b", "http://c"] {
                let kind = if n % 2 == 0 {
                    EventKind::AppDown
                } else {
                    EventKind::AppUp
                };
                let event = app_event(kind, address, 1_000 + n);
                if let Some(planned) = plan(&db, &event, event.at).unwrap() {
                    *gone.entry(address).or_insert(0) += 1;
                    last.insert(address, planned.routed.keeps_changing);
                }
            }
        }
        for address in ["http://a", "http://b", "http://c"] {
            assert_eq!(gone[address], 6, "six an hour for {address}");
            assert!(last[address], "the sixth says it keeps changing");
        }
        // 18 of the place's 20 are used; a machine alert still goes out.
        let machine = Event {
            kind: EventKind::MachineWarning,
            subject: "m".into(),
            at: 1_200,
            address: None,
            urgent: false,
        };
        let planned = plan(&db, &machine, 1_200).unwrap();
        assert!(planned.is_some(), "machine alerts still go out");
        assert_eq!(planned.unwrap().granted[0].0, id);
        // An hour later the monitor may alert again.
        let later = app_event(EventKind::AppDown, "http://a", 1_000 + 3_700);
        assert!(plan(&db, &later, later.at).unwrap().is_some());
    }

    #[test]
    fn deleting_the_only_chosen_place_means_nobody_not_everyone() {
        let db = app_db();
        let one = place(&db, "one", &[EventKind::AppDown]);
        let two = place(&db, "two", &[EventKind::AppDown]);
        monitors::set_places(&db, "http://a", &[one]).unwrap();
        remove(&db, one).unwrap();
        assert!(monitors::only_chosen(&db, "http://a").unwrap());
        assert!(places_of(&db, &app_event(EventKind::AppDown, "http://a", 1)).is_empty());
        // Others are not affected, and choosing "every place" mends it.
        assert_eq!(
            places_of(&db, &app_event(EventKind::AppDown, "http://b", 2)),
            [two]
        );
        monitors::set_places(&db, "http://a", &[]).unwrap();
        assert_eq!(
            places_of(&db, &app_event(EventKind::AppDown, "http://a", 3)),
            [two]
        );
    }

    #[test]
    fn a_monitors_hour_is_given_back_when_no_place_has_room() {
        let db = app_db();
        let id = place(&db, "one", &[EventKind::AppDown]);
        db.execute(
            "UPDATE alert_destinations SET hour_start = 1000, hour_count = 20 WHERE id = ?1",
            [id],
        )
        .unwrap();
        let count = |db: &Connection| -> i64 {
            db.query_row(
                "SELECT alert_hour_count FROM monitors WHERE address = 'http://a'",
                [],
                |row| row.get(0),
            )
            .unwrap()
        };
        for n in 0..10 {
            let event = app_event(EventKind::AppDown, "http://a", 1_000 + n);
            assert!(plan(&db, &event, event.at).unwrap().is_none(), "all Quiet");
        }
        assert_eq!(count(&db), 0, "nothing was told, so nothing was counted");
        assert_eq!(
            monitors::take_hour(&db, "http://a", 1_100).unwrap(),
            monitors::MonitorAllowance::Send
        );
    }

    /// 2026-12-23: held back from the places, kept for the bell, and nothing
    /// used up, so the same trouble in the morning is told as new.
    #[test]
    fn quiet_hours_hold_back_what_a_place_would_get() {
        let db = app_db();
        db.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, owner, created_at)
             VALUES (1, 'Sam', 'sam', 'x', 'admin', 1, 0);",
        )
        .unwrap();
        place(
            &db,
            "one",
            &[
                EventKind::AppDown,
                EventKind::MachineWarning,
                EventKind::BackupFailed,
            ],
        );
        assert!(
            quiet::set(
                &db,
                &quiet::Quiet {
                    on: true,
                    ..quiet::Quiet::default()
                }
            )
            .unwrap()
        );
        let at = |text: &str| text.parse::<jiff::Timestamp>().unwrap().as_second();
        let night = at("2026-12-23T23:30:00Z");
        let morning = at("2026-12-24T07:00:00Z");
        let event = |kind, urgent| Event {
            kind,
            subject: "it".into(),
            at: night,
            address: None,
            urgent,
        };
        let sent = |event: &Event, now| note_and_plan(&db, event, now).unwrap().is_some();
        let marks = || -> Vec<bool> {
            db.prepare("SELECT held FROM notifications ORDER BY id")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let down = app_event(EventKind::AppDown, "http://a", night);
        assert!(!sent(&down, night));
        let backup = event(EventKind::BackupFailed, false);
        assert!(!sent(&backup, night));
        assert!(!sent(&backup, night + 60), "a repeat isn't held twice");
        // No place takes this one, so it isn't said to be held back.
        assert!(!sent(&event(EventKind::DeviceNew, false), night));
        assert!(
            sent(&event(EventKind::MachineWarning, true), night),
            "urgent"
        );
        assert_eq!(marks(), [true, true, false, false]);
        assert_eq!(quiet::held_between(&db, night, morning).unwrap(), 2);
        assert_eq!(quiet::now(&db, night + 90).unwrap().held, Some(2));
        assert_eq!(quiet::now(&db, morning).unwrap().held, None);
        // After they end the same is sent.
        assert!(sent(&backup, morning));
        // Urgent ones are held too when they aren't let through.
        let strict = quiet::Quiet {
            urgent: false,
            ..quiet::get(&db).unwrap()
        };
        assert!(quiet::set(&db, &strict).unwrap());
        assert!(!sent(&event(EventKind::MachineWarning, true), night));
    }

    /// Records one round for `http://a` and delivers what it made, as
    /// `keep_alerting` would: the kinds that went to a place.
    fn round_and_deliver(db: &Connection, up: bool, now: i64) -> (usize, Vec<&'static str>) {
        crate::uptime::record(
            db,
            &[(
                crate::uptime::Target {
                    address: "http://a".into(),
                    name: "a".into(),
                    trusted: None,
                    health: None,
                    timing: Default::default(),
                    exact: false,
                    login: None,
                },
                up,
                up.then_some(5),
            )],
            now,
        )
        .unwrap();
        let rows: Vec<(String, Option<String>)> = db
            .prepare("SELECT kind, address FROM event_outbox ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        db.execute("DELETE FROM event_outbox", []).unwrap();
        let mut told = Vec::new();
        for (kind, address) in &rows {
            let kind = EventKind::from_key(kind).unwrap();
            let event = Event {
                kind,
                subject: "a".into(),
                at: now,
                address: address.clone(),
                urgent: false,
            };
            if plan(db, &event, now).unwrap().is_some() {
                monitors::set_told(db, "http://a", kind == EventKind::AppUp).unwrap();
                told.push(kind.key());
            }
        }
        (rows.len(), told)
    }

    #[test]
    fn a_monitor_that_flaps_past_six_and_stays_down_is_told_once_the_hour_is_over() {
        let db = app_db();
        place(&db, "one", &[EventKind::AppDown, EventKind::AppUp]);
        let mut now = 1_000;
        let mut told = Vec::new();
        let step = |up: bool, now: &mut i64| {
            let (_, got) = round_and_deliver(&db, up, *now);
            *now += 60;
            got
        };
        told.extend(step(true, &mut now));
        // Three down-up flaps: six changes, the sixth is "up".
        for _ in 0..3 {
            for up in [false, false, true] {
                told.extend(step(up, &mut now));
            }
        }
        assert_eq!(told.len(), 6, "{told:?}");
        assert_eq!(told.last(), Some(&"app_up"));
        // Down again and it stays down: held back, not told.
        for _ in 0..10 {
            assert!(step(false, &mut now).is_empty());
        }
        // Once the hour is over, exactly one app_down goes out.
        let late = 1_000 + 3_700;
        let (made, got) = round_and_deliver(&db, false, late);
        assert_eq!((made, got), (1, vec!["app_down"]));
        for n in 1..5 {
            let (made, _) = round_and_deliver(&db, false, late + n * 60);
            assert_eq!(made, 0, "no more, the state is told");
        }
    }

    /// A flapping app's last alert promises its latest state: quiet hours
    /// put that off, they don't lose it.
    #[test]
    fn a_promised_state_waits_for_quiet_hours_to_end() {
        let db = app_db();
        place(&db, "one", &[EventKind::AppDown, EventKind::AppUp]);
        let on = quiet::Quiet {
            on: true,
            ..quiet::Quiet::default()
        };
        assert!(quiet::set(&db, &on).unwrap());
        // From 23:00 until 07:00: its hour began at 22:50.
        let night = 23 * 60 * 60;
        round_and_deliver(&db, true, night - 3_600);
        db.execute(
            "UPDATE monitors SET told_up = 0, alert_held = 1, alert_hour_start = ?1",
            [night - 600],
        )
        .unwrap();
        for at in [night + 3_600, night + 2 * 3_600] {
            assert_eq!(round_and_deliver(&db, true, at).0, 0, "not in quiet hours");
        }
        let morning = night + 8 * 3_600;
        assert_eq!(
            round_and_deliver(&db, true, morning),
            (1, vec!["app_up"]),
            "told once they end"
        );
        assert_eq!(round_and_deliver(&db, true, morning + 60).0, 0);
    }

    #[test]
    fn still_down_has_words() {
        let alert = alert_for(&app_event(EventKind::AppStillDown, "http://a", 1));
        assert_eq!(alert.title, "App still not answering");
    }
}
