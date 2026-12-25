//! Events (step 29, `f107`): things that happened, delivered to holders
//! granted the `hear_events` capability for that kind.
//!
//! Each event is written to `event_outbox` **in the same transaction** as
//! what happened ([`record`]), so nothing is announced for a change that
//! was undone. [`keep_delivering`] sends them on every second and deletes
//! them: nothing is kept, and a holder that isn't listening misses it. A
//! listener ([`Events::subscribe`]) gets only the kinds its holder may hear,
//! checked as each event arrives, so a removed grant stops at once.
//!
//! Listeners arrive with the API's webhooks (`s54`) and code plugins
//! (`s37`).

use rusqlite::Connection;
use tokio::sync::broadcast;

use crate::capabilities::{Capability, Holder};
use crate::db::Db;

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    MemberJoined,
    MemberLeft,
    /// A member's time ran out and their account was locked (#315).
    /// `subject`: their username.
    MemberExpired,
    AppDown,
    AppUp,
    /// An app is still not answering, told again every few checks the admin
    /// chose (U3). Goes wherever [`EventKind::AppDown`] goes: it has no tick
    /// box of its own. `subject`: the app's name.
    AppStillDown,
    BackupFinished,
    BackupFailed,
    EdgeWarning,
    /// A certificate runs out soon (step 38). `subject`: the address and how soon.
    CertExpiring,
    /// A domain registration runs out soon.
    DomainExpiring,
    /// An admin signed in from an address not seen for them lately.
    AdminSignIn,
    /// An address was stopped for wrong passwords, or an account got many.
    FailedSignIns,
    /// Scheduled backups are on, but there is no recent good one.
    BackupStale,
    /// A Co-Admin acted on something the Admin made (revoked their token).
    /// `subject`: who, what and which.
    CoAdminAction,
    /// A container's update failed and the old one was put back (step 44d).
    /// `subject`: the container and machine.
    UpdatePutBack,
    /// A container's update went wrong and couldn't be put back: the app
    /// may be down (step 44d). `subject`: the container and machine.
    UpdateBroken,
    /// Something is wrong on a machine, or got worse (step 44e): a disk
    /// nearly full, running hot, a container in trouble, not heard from.
    /// `subject`: the machine and what.
    MachineWarning,
    /// That cleared.
    MachineCleared,
    /// Bottleship itself stopped answering: never recorded by Bottleship
    /// (it can't, being down); the watcher machine sends it (step 44f).
    /// Destinations that tick it get a copy at the watcher.
    BottleshipDown,
    /// Cloudflare (step 43) couldn't be kept right: once until it works.
    CloudflareProblem,
    /// Home's public address changed, and Cloudflare's records with it.
    CloudflareAddress,
    /// A device joined the home network for the first time (step 44).
    DeviceNew,
    /// A known device's name or maker changed (step 52, f153).
    DeviceChanged,
    /// A known device answers on a port it didn't before (step 52, f153).
    DevicePortNew,
    /// A known device hasn't been seen for the days chosen (step 52, f153).
    DeviceGone,
    /// A known device's own certificate (read on its https port) ends in
    /// three weeks or less, in a week or less, or has ended (S1).
    DeviceCertificate,
    /// A device answers on telnet, or as a Docker or Podman API with no
    /// password (S3, the service check).
    DeviceExposed,
    /// A number's alert rule started (step 49c): above or below its value
    /// for its minutes. `subject`: the tile, the number and its value.
    NumberAlert,
    /// That number is back to normal.
    NumberCleared,
    /// A job that pings a heartbeat didn't in time (step 49e). `subject`:
    /// the heartbeat's name.
    HeartbeatLate,
    /// It pinged again.
    HeartbeatBack,
    /// A job said it failed, at its heartbeat's `/fail` address (Status,
    /// 0.0.5). `subject`: the heartbeat's name.
    HeartbeatFailed,
    /// A job started (its heartbeat's `/start` address) and didn't finish in
    /// the time its heartbeat allows (Status, 0.0.5). `subject`: the name.
    HeartbeatStuck,
    /// Suricata flagged something at or above the admin's alert floor (step
    /// 50b). `subject`: the rule's name, the source and the machine. Never
    /// for plugins or tokens: see [`EventKind::is_admins_only`].
    IntrusionAlert,
    /// Suricata stopped on a machine (no stats for 5 minutes). `subject`:
    /// the machine.
    SuricataStopped,
    /// It is running again.
    SuricataBack,
    /// Someone sent a report to the admins (#468). `subject`: its number,
    /// kind, title and who sent it. Admins only: it holds a person's words.
    ReportNew,
    /// A container alert rule matched (C6): a log line, processor or memory
    /// use, or something that happened to a container. `subject`: the
    /// rule, the container, the machine and what (log words redacted).
    /// Admins only: a log line can hold anything.
    ContainerAlert,
    /// A stack's new version from Git didn't start, so Ghostship put the
    /// last one back (C4). `subject`: the stack and machine.
    StackPutBack,
    /// A stack's new version from Git waits for an admin: it asks for more
    /// than the approved one, or couldn't be checked (C4). `subject`: the
    /// stack and machine.
    StackWaiting,
    /// A scheduled job (removing unused images, updating in the window)
    /// didn't work on a machine (C4). `subject`: the job and machine.
    ContainerJobFailed,
    /// Frigate detected something in a zone an admin picked (0.0.6).
    /// `subject`: what, the zone and the camera. Admins only: it says who
    /// or what is at the house.
    CameraZone,
    /// An app Bottleship guards can be reached past its sign-in: another
    /// router in Traefik serves it.
    AppOpened,
    /// A host's waiting system updates include security ones (0.0.6), at
    /// most once a week for each host. `subject`: the whole message.
    SecurityUpdates,
    /// A host started again since its last reading. `subject`: the whole
    /// message.
    HostRestarted,
    /// A release newer than this Bottleship is out, once for each.
    /// `subject`: the whole message.
    NewBottleship,
    /// A switch port runs slower than it did, for ten minutes. Looked for
    /// only while a place takes it. `subject`: the whole message.
    LinkSlowed,
    /// At the pace of the last two weeks a host's disk is full in less than
    /// two more. `subject`: the whole message.
    DiskFullSoon,
    /// Ghostship's daily look found newer images for containers on a host,
    /// at most once a day for each host. `subject`: the whole message.
    AppUpdates,
    /// An app has taken much longer than usual to answer for ten minutes.
    /// Looked for only while a place takes it. `subject`: the whole message.
    AppSlow,
    /// The internet at home was down, told when it is back. Looked for only
    /// while a place takes it. `subject`: the whole message.
    InternetOut,
    /// A device an admin chose hasn't been seen for ten minutes. `subject`:
    /// the whole message.
    DeviceOffline,
    /// Someone asked for a film or show in a connected Seerr. Looked for only
    /// while a place takes it. `subject`: the whole message.
    MediaRequest,
    /// What happened this week, on Sunday morning, only while a place takes
    /// it. `subject`: the whole message.
    WeeklySummary,
}

impl EventKind {
    pub const ALL: [Self; 55] = [
        Self::MemberJoined,
        Self::MemberLeft,
        Self::MemberExpired,
        Self::AppDown,
        Self::AppUp,
        Self::AppStillDown,
        Self::BackupFinished,
        Self::BackupFailed,
        Self::EdgeWarning,
        Self::CertExpiring,
        Self::DomainExpiring,
        Self::AdminSignIn,
        Self::FailedSignIns,
        Self::BackupStale,
        Self::CoAdminAction,
        Self::UpdatePutBack,
        Self::UpdateBroken,
        Self::MachineWarning,
        Self::MachineCleared,
        Self::BottleshipDown,
        Self::CloudflareProblem,
        Self::CloudflareAddress,
        Self::DeviceNew,
        Self::DeviceChanged,
        Self::DevicePortNew,
        Self::DeviceGone,
        Self::DeviceCertificate,
        Self::DeviceExposed,
        Self::NumberAlert,
        Self::NumberCleared,
        Self::HeartbeatLate,
        Self::HeartbeatBack,
        Self::HeartbeatFailed,
        Self::HeartbeatStuck,
        Self::IntrusionAlert,
        Self::SuricataStopped,
        Self::SuricataBack,
        Self::ReportNew,
        Self::ContainerAlert,
        Self::StackPutBack,
        Self::StackWaiting,
        Self::ContainerJobFailed,
        Self::CameraZone,
        Self::AppOpened,
        Self::SecurityUpdates,
        Self::HostRestarted,
        Self::NewBottleship,
        Self::LinkSlowed,
        Self::DiskFullSoon,
        Self::AppUpdates,
        Self::AppSlow,
        Self::InternetOut,
        Self::DeviceOffline,
        Self::MediaRequest,
        Self::WeeklySummary,
    ];

    /// How it is stored, and the `hear_events` target for it.
    pub fn key(self) -> &'static str {
        match self {
            Self::MemberJoined => "member_joined",
            Self::MemberLeft => "member_left",
            Self::MemberExpired => "member_expired",
            Self::AppDown => "app_down",
            Self::AppUp => "app_up",
            Self::AppStillDown => "app_still_down",
            Self::BackupFinished => "backup_finished",
            Self::BackupFailed => "backup_failed",
            Self::EdgeWarning => "edge_warning",
            Self::CertExpiring => "cert_expiring",
            Self::DomainExpiring => "domain_expiring",
            Self::AdminSignIn => "admin_sign_in",
            Self::CoAdminAction => "co_admin_action",
            Self::UpdatePutBack => "update_put_back",
            Self::UpdateBroken => "update_broken",
            Self::MachineWarning => "machine_warning",
            Self::MachineCleared => "machine_cleared",
            Self::BottleshipDown => "bottleship_down",
            Self::CloudflareProblem => "cloudflare_problem",
            Self::CloudflareAddress => "cloudflare_address",
            Self::DeviceNew => "device_new",
            Self::DeviceChanged => "device_changed",
            Self::DevicePortNew => "device_port_new",
            Self::DeviceGone => "device_gone",
            Self::DeviceCertificate => "device_certificate",
            Self::DeviceExposed => "device_exposed",
            Self::NumberAlert => "number_alert",
            Self::NumberCleared => "number_cleared",
            Self::HeartbeatLate => "heartbeat_late",
            Self::HeartbeatBack => "heartbeat_back",
            Self::HeartbeatFailed => "heartbeat_failed",
            Self::HeartbeatStuck => "heartbeat_stuck",
            Self::IntrusionAlert => "intrusion_alert",
            Self::SuricataStopped => "suricata_stopped",
            Self::SuricataBack => "suricata_back",
            Self::ContainerAlert => "container_alert",
            Self::StackPutBack => "stack_put_back",
            Self::StackWaiting => "stack_waiting",
            Self::ContainerJobFailed => "container_job_failed",
            Self::FailedSignIns => "failed_sign_ins",
            Self::BackupStale => "backup_stale",
            Self::ReportNew => "report_new",
            Self::CameraZone => "camera_zone",
            Self::AppOpened => "app_opened",
            Self::SecurityUpdates => "security_updates",
            Self::HostRestarted => "host_restarted",
            Self::NewBottleship => "new_bottleship",
            Self::LinkSlowed => "link_slowed",
            Self::DiskFullSoon => "disk_full_soon",
            Self::AppUpdates => "app_updates",
            Self::AppSlow => "app_slow",
            Self::InternetOut => "internet_out",
            Self::DeviceOffline => "device_offline",
            Self::MediaRequest => "media_request",
            Self::WeeklySummary => "weekly_summary",
        }
    }

    /// The kind a grant or a tick box is checked under: "still down" is
    /// heard by whoever hears "down".
    pub fn grant_key(self) -> &'static str {
        match self {
            Self::AppStillDown => Self::AppDown.key(),
            kind => kind.key(),
        }
    }

    /// The three app alerts, which are about one monitor (U3).
    pub fn is_app_alert(self) -> bool {
        matches!(self, Self::AppDown | Self::AppUp | Self::AppStillDown)
    }

    /// The kinds this one says are over, for the same thing. Give a new
    /// kind that says something is right again its line here: the timeline
    /// on Activity, Alerts then matches the two by itself.
    pub fn ends(self) -> &'static [Self] {
        match self {
            Self::AppUp => &[Self::AppDown, Self::AppStillDown],
            Self::MachineCleared => &[Self::MachineWarning],
            Self::NumberCleared => &[Self::NumberAlert],
            Self::HeartbeatBack => &[
                Self::HeartbeatLate,
                Self::HeartbeatFailed,
                Self::HeartbeatStuck,
            ],
            Self::SuricataBack => &[Self::SuricataStopped],
            _ => &[],
        }
    }

    /// Whether another kind can say this one is over.
    pub fn can_end(self) -> bool {
        Self::ALL.iter().any(|kind| kind.ends().contains(&self))
    }

    /// How a list marks it. A kind not named here is worth a look.
    pub fn tone(self, subject: &str) -> Tone {
        match self {
            // A host says itself how bad it is.
            Self::MachineWarning if !subject.ends_with("(critical)") => Tone::Look,
            Self::NumberAlert => Tone::Look,
            Self::BackupFailed
            | Self::BackupStale
            | Self::UpdateBroken
            | Self::BottleshipDown
            | Self::ContainerJobFailed
            | Self::AppOpened
            | Self::InternetOut
            | Self::DeviceOffline => Tone::Problem,
            Self::BackupFinished => Tone::Good,
            Self::MemberJoined
            | Self::MemberLeft
            | Self::MemberExpired
            | Self::DeviceNew
            | Self::CloudflareAddress
            | Self::CameraZone
            | Self::ReportNew
            | Self::NewBottleship
            | Self::AppUpdates
            | Self::MediaRequest
            | Self::WeeklySummary => Tone::Info,
            kind if !kind.ends().is_empty() => Tone::Good,
            kind if kind.can_end() => Tone::Problem,
            _ => Tone::Look,
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// Kinds whose subject is the whole message, sent as it is: no words of
    /// the kind before it, and no "About" (0.0.6).
    pub fn says_it_all(self) -> bool {
        matches!(
            self,
            Self::SecurityUpdates
                | Self::HostRestarted
                | Self::NewBottleship
                | Self::LinkSlowed
                | Self::DiskFullSoon
                | Self::AppUpdates
                | Self::AppSlow
                | Self::InternetOut
                | Self::DeviceOffline
                | Self::MediaRequest
                | Self::WeeklySummary
        )
    }

    /// Which group a settings page lists it under (#201: one shared list,
    /// so Notifications and Tokens group events the same way).
    pub fn group(self) -> EventGroup {
        match self {
            Self::MemberJoined
            | Self::MemberLeft
            | Self::MemberExpired
            | Self::AdminSignIn
            | Self::FailedSignIns
            | Self::CoAdminAction
            | Self::ReportNew => EventGroup::Accounts,
            Self::AppDown
            | Self::AppUp
            | Self::AppStillDown
            | Self::AppSlow
            | Self::MediaRequest
            | Self::HeartbeatLate
            | Self::HeartbeatBack
            | Self::HeartbeatFailed
            | Self::HeartbeatStuck
            | Self::NumberAlert
            | Self::NumberCleared
            | Self::CameraZone => EventGroup::Apps,
            Self::BackupFinished | Self::BackupFailed | Self::BackupStale => EventGroup::Backups,
            Self::CertExpiring
            | Self::DomainExpiring
            | Self::EdgeWarning
            | Self::AppOpened
            | Self::CloudflareProblem
            | Self::CloudflareAddress => EventGroup::Address,
            Self::NewBottleship | Self::BottleshipDown | Self::WeeklySummary => {
                EventGroup::Bottleship
            }
            Self::MachineWarning
            | Self::MachineCleared
            | Self::SecurityUpdates
            | Self::HostRestarted
            | Self::DiskFullSoon
            | Self::AppUpdates
            | Self::UpdatePutBack
            | Self::UpdateBroken
            | Self::ContainerAlert
            | Self::StackPutBack
            | Self::StackWaiting
            | Self::ContainerJobFailed => EventGroup::Machines,
            Self::DeviceNew
            | Self::DeviceChanged
            | Self::DevicePortNew
            | Self::DeviceGone
            | Self::DeviceCertificate
            | Self::DeviceExposed
            | Self::LinkSlowed
            | Self::InternetOut
            | Self::DeviceOffline => EventGroup::Network,
            Self::IntrusionAlert | Self::SuricataStopped | Self::SuricataBack => {
                EventGroup::Intrusions
            }
        }
    }

    /// Kinds only admins' alert services get: never a code plugin, never a
    /// program token (not even one an admin ticks it for). Suricata's
    /// alerts name devices at home and what was seen on the network (step
    /// 50: "no plugin or token can read security alerts").
    pub fn is_admins_only(self) -> bool {
        matches!(
            self,
            Self::IntrusionAlert
                | Self::SuricataStopped
                | Self::SuricataBack
                | Self::ReportNew
                | Self::CameraZone
                | Self::AppOpened
        )
    }
}

/// How an alert is marked in a list, the worst last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tone {
    Good,
    Info,
    Look,
    Problem,
}

/// The groups events are listed in, in the order shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventGroup {
    /// Bottleship itself: a new version, not answering, its weekly summary.
    Bottleship,
    Accounts,
    Apps,
    Backups,
    Address,
    Machines,
    Network,
    Intrusions,
}

impl EventGroup {
    pub const ALL: [Self; 8] = [
        Self::Bottleship,
        Self::Accounts,
        Self::Apps,
        Self::Backups,
        Self::Address,
        Self::Machines,
        Self::Network,
        Self::Intrusions,
    ];
}

/// One event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub kind: EventKind,
    /// What it is about: a username, an app's name, a backup's file name.
    pub subject: String,
    pub at: i64,
    /// The monitor an app event is about, or the thing another one is about
    /// ([`record_about`]). Kept inside Bottleship, to route the alert and to
    /// match it with its end: never sent to webhooks, plugins or the API.
    pub address: Option<String>,
    /// A host offline or a drive failing: quiet hours can let it through.
    pub urgent: bool,
}

/// The longest subject kept.
const MAX_SUBJECT_CHARS: usize = 200;
/// How many events wait for a slow listener before it misses some.
const WAITING: usize = 256;

/// Notes an event, inside the transaction that made it happen.
pub fn record(db: &Connection, kind: EventKind, subject: &str, now: i64) -> rusqlite::Result<()> {
    record_for(db, kind, subject, None, now)
}

/// Notes an event about one monitor, so its alert goes where that monitor's
/// places say (U3).
pub fn record_for(
    db: &Connection,
    kind: EventKind,
    subject: &str,
    address: Option<&str>,
    now: i64,
) -> rusqlite::Result<()> {
    keep(db, kind, subject, address, false, now)
}

/// Notes an event quiet hours can let through ([`Event::urgent`]).
pub fn record_urgent(
    db: &Connection,
    kind: EventKind,
    subject: &str,
    now: i64,
) -> rusqlite::Result<()> {
    keep(db, kind, subject, None, true, now)
}

/// What [`record_about`]'s things begin with: a monitor's address, a host's
/// condition (`<machine>/<kind>/<subject>`), a number's rule.
pub const APP: &str = "app:";
pub const HOST: &str = "host:";
pub const RULE: &str = "rule:";

/// Notes an event with the thing it is about, the same for a problem and its
/// end however each is worded, so Activity, Alerts can match them.
pub fn record_about(
    db: &Connection,
    kind: EventKind,
    subject: &str,
    thing: &str,
    urgent: bool,
    now: i64,
) -> rusqlite::Result<()> {
    keep(db, kind, subject, Some(thing), urgent, now)
}

fn keep(
    db: &Connection,
    kind: EventKind,
    subject: &str,
    address: Option<&str>,
    urgent: bool,
    now: i64,
) -> rusqlite::Result<()> {
    let subject: String = subject.chars().take(MAX_SUBJECT_CHARS).collect();
    db.execute(
        "INSERT INTO event_outbox (kind, subject, at, address, urgent) VALUES (?1, ?2, ?3, ?4, ?5)",
        (kind.key(), subject, now, address, urgent),
    )?;
    Ok(())
}

/// One waiting event: kind, subject, when, the monitor's address, and
/// whether it is urgent.
type Waiting = (String, String, i64, Option<String>, bool);

/// Takes what waits in the outbox (kind, subject, when, monitor), oldest first.
///
/// An empty outbox is only read, never written: this runs every second, and a
/// bare `DELETE FROM event_outbox` rewrites the table's page even when it is
/// empty (SQLite's truncate shortcut), about 350 MB a day on an idle board's
/// SD card. Deleting by id also keeps that shortcut away when there are rows.
fn take_waiting(db: &mut Connection) -> rusqlite::Result<Vec<Waiting>> {
    let transaction = db.transaction()?;
    let rows = transaction
        .prepare("SELECT id, kind, subject, at, address, urgent FROM event_outbox ORDER BY id")?
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                (
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, bool>(5)?,
                ),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if let Some((last, _)) = rows.last() {
        transaction.execute("DELETE FROM event_outbox WHERE id <= ?1", [last])?;
    }
    transaction.commit()?;
    Ok(rows.into_iter().map(|(_, event)| event).collect())
}

/// Bottleship's events: where they are sent on, and where listeners join.
#[derive(Clone)]
pub struct Events {
    db: Db,
    sender: broadcast::Sender<Event>,
}

impl Events {
    pub fn new(db: Db) -> Self {
        let (sender, _) = broadcast::channel(WAITING);
        Self { db, sender }
    }

    /// Sends on what is waiting in the outbox, and deletes it.
    pub async fn deliver(&self) -> Result<usize, crate::auth::AuthError> {
        let waiting = self
            .db
            .call(take_waiting)
            .await
            .map_err(crate::auth::AuthError::Db)?;
        let count = waiting.len();
        for (kind, subject, at, address, urgent) in waiting {
            if let Some(kind) = EventKind::from_key(&kind) {
                // No listeners is fine: nothing is kept.
                let _ = self.sender.send(Event {
                    kind,
                    subject,
                    at,
                    address,
                    urgent,
                });
            }
        }
        Ok(count)
    }

    /// Every event, unfiltered: for sending to programs (`crate::api`),
    /// which checks each program's grants itself.
    pub fn subscribe_all(&self) -> broadcast::Receiver<Event> {
        self.sender.subscribe()
    }

    /// Listens as `holder`: only the kinds it may hear come through.
    pub fn subscribe(&self, holder: Holder) -> Subscription {
        Subscription {
            db: self.db.clone(),
            holder,
            receiver: self.sender.subscribe(),
        }
    }
}

/// One holder listening.
pub struct Subscription {
    db: Db,
    holder: Holder,
    receiver: broadcast::Receiver<Event>,
}

impl Subscription {
    /// The next event this holder may hear. `None` when Bottleship stops.
    /// Events missed by a slow listener are skipped.
    pub async fn next(&mut self) -> Option<Event> {
        loop {
            match self.receiver.recv().await {
                Ok(event) if event.kind.is_admins_only() => {}
                Ok(event) => {
                    let may = crate::capabilities::check(
                        &self.db,
                        self.holder.clone(),
                        Capability::HearEvents,
                        event.kind.grant_key().to_string(),
                    )
                    .await
                    .unwrap_or(false);
                    if may {
                        return Some(event);
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

/// Sends events on every second, for as long as Bottleship runs.
pub async fn keep_delivering(events: Events) {
    let mut every_second = tokio::time::interval(std::time::Duration::from_secs(1));
    every_second.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every_second.tick().await;
        if let Err(error) = events.deliver().await {
            eprintln!("Bottleship could not send its events on: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn every_event_kind_has_one_stored_name() {
        for kind in EventKind::ALL {
            assert_eq!(EventKind::from_key(kind.key()), Some(kind));
        }
    }

    /// How many times the database file has changed, as another connection
    /// sees it (SQLite's `data_version`).
    fn changes_seen(other: &Connection) -> i64 {
        other
            .query_row("PRAGMA data_version", [], |row| row.get(0))
            .unwrap()
    }

    // An idle Bottleship looks at the outbox every second. Rewriting the
    // empty table each time cost an SD card about 350 MB a day (step 45).
    #[test]
    fn an_empty_outbox_is_looked_at_without_writing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("events.db");
        let mut db = Connection::open(&path).unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        crate::db::migrate(&mut db).unwrap();
        let other = Connection::open(&path).unwrap();
        let before = changes_seen(&other);

        for _ in 0..3 {
            assert!(take_waiting(&mut db).unwrap().is_empty());
        }
        assert_eq!(changes_seen(&other), before, "an empty outbox was written");

        record(&db, EventKind::MemberJoined, "ada", 7).unwrap();
        let taken = take_waiting(&mut db).unwrap();
        assert_eq!(
            taken,
            vec![(
                "member_joined".to_string(),
                "ada".to_string(),
                7,
                None,
                false
            )]
        );
        assert!(take_waiting(&mut db).unwrap().is_empty(), "sent twice");
    }

    #[test]
    fn every_event_kind_can_be_stored() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        for kind in EventKind::ALL {
            assert!(
                record(&db, kind, "x", 1).is_ok(),
                "{} can't be stored",
                kind.key()
            );
        }
    }

    #[test]
    fn migration_99_keeps_waiting_events_and_adds_the_columns() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate_to(&mut db, 98).unwrap();
        db.execute(
            "INSERT INTO event_outbox (kind, subject, at) VALUES ('app_down', 'Old', 5)",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO monitors (address, name, seen_at) VALUES ('http://a', 'A', 1)",
            [],
        )
        .unwrap();
        crate::db::migrate(&mut db).unwrap();
        let (kind, address): (String, Option<String>) = db
            .query_row("SELECT kind, address FROM event_outbox", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!((kind.as_str(), address), ("app_down", None));
        let (resend, hour): (i64, i64) = db
            .query_row(
                "SELECT resend_every, alert_hour_count FROM monitors",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((resend, hour), (0, 0), "the defaults");
        for bad in [-1, 1001] {
            assert!(
                db.execute("UPDATE monitors SET resend_every = ?1", [bad])
                    .is_err(),
                "{bad}"
            );
        }
        db.execute("UPDATE monitors SET resend_every = 1000", [])
            .unwrap();
        record_for(&db, EventKind::AppStillDown, "A", Some("http://a"), 9).unwrap();
        assert!(
            db.execute(
                "INSERT INTO event_outbox (kind, subject, at) VALUES ('nonsense', 'x', 1)",
                []
            )
            .is_err(),
            "the CHECK still holds"
        );
    }

    #[test]
    fn still_down_is_heard_wherever_down_is() {
        assert_eq!(EventKind::AppStillDown.grant_key(), "app_down");
        assert_eq!(EventKind::AppUp.grant_key(), "app_up");
        assert_eq!(EventKind::AppStillDown.group(), EventGroup::Apps);
    }

    #[test]
    fn what_is_about_bottleship_itself_is_one_group_and_the_first() {
        assert_eq!(EventGroup::ALL[0], EventGroup::Bottleship);
        let own: Vec<EventKind> = EventKind::ALL
            .into_iter()
            .filter(|kind| kind.group() == EventGroup::Bottleship)
            .collect();
        assert_eq!(own.len(), 3);
        assert!(own.contains(&EventKind::NewBottleship));
        assert!(own.contains(&EventKind::BottleshipDown));
        assert!(own.contains(&EventKind::WeeklySummary));
    }

    #[test]
    fn a_grant_of_app_down_hears_still_down_and_one_of_app_up_does_not() {
        use crate::capabilities::{Grant, Holder, allowed, set_grants};
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let hears = |db: &Connection, holder: &Holder, kind: EventKind| {
            allowed(db, holder, Capability::HearEvents, kind.grant_key()).unwrap()
        };
        for (holder, other) in [
            (Holder::Token(1), Holder::Token(2)),
            (Holder::Plugin("a".into()), Holder::Plugin("b".into())),
        ] {
            set_grants(
                &db,
                &holder,
                &[Grant::new(Capability::HearEvents, "app_down")],
                1,
            )
            .unwrap();
            set_grants(
                &db,
                &other,
                &[Grant::new(Capability::HearEvents, "app_up")],
                1,
            )
            .unwrap();
            assert!(hears(&db, &holder, EventKind::AppStillDown));
            assert!(hears(&db, &holder, EventKind::AppDown));
            assert!(!hears(&db, &holder, EventKind::AppUp));
            assert!(!hears(&db, &other, EventKind::AppStillDown));
            assert!(hears(&db, &other, EventKind::AppUp));
        }
    }
}
