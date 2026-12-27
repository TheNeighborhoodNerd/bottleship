//! System services on bare metal (step 49d-2, f137): the state of the
//! systemd units the host named (`GHOSTSHIP_UNITS`), and starting, stopping
//! or restarting them with `unit_control`.
//!
//! The host decides which units exist for Ghostship; Bottleship can neither
//! add one nor widen the list. A deny list stops a typo from exposing SSH,
//! the bus or systemd itself, and is checked on the name typed **and** on
//! the unit's own `Id` and every alias (`Names`) after systemd loads it
//! (on Debian `sshd.service` is an alias of `ssh.service`), when reading
//! and again before each action. polkit is the host-side boundary for
//! control (see docs/GHOSTSHIP.md); reading needs no rule.

use std::time::Duration;

use ghostship_engine::taken::{self, Claim, Podman};
use ghostship_proto::stacks::files::project_in;
use ghostship_proto::units::{MAX_DESCRIPTION, MAX_UNITS, Unit, UnitAction, unit_allowed};
use zbus::Connection;

use crate::config::Settings;
use crate::systemd::{UNIT, proxy, said, unit_path};

/// A unit's properties as systemd gave them, before they are checked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Raw {
    pub id: String,
    pub names: Vec<String>,
    pub load: String,
    pub active: String,
    pub sub: String,
    /// `StateChangeTimestamp`: microseconds since 1970, 0 if never.
    pub since_usec: u64,
    pub description: String,
}

/// A state word as shown: lower-case letters and hyphens, short; anything
/// else is "unknown" (a unit's own text never travels as a state).
fn state_word(word: &str) -> String {
    if !word.is_empty()
        && word.len() <= 20
        && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
    {
        word.to_string()
    } else {
        "unknown".to_string()
    }
}

/// A description: no control characters, cut to [`MAX_DESCRIPTION`].
fn description(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_DESCRIPTION)
        .collect()
}

/// What Bottleship is told about a listed unit, from what systemd said.
/// Refused (`Err`) when the name isn't allowed, or the unit's `Id` or any
/// alias is (an alias of a denied unit must not be read or acted on).
pub fn to_unit(listed: &str, raw: &Raw) -> Result<Unit, String> {
    if !unit_allowed(listed) {
        return Err(format!("{listed} isn't a service Ghostship reads"));
    }
    if !alias_ok(raw) {
        return Err(format!(
            "{listed} is another name for a service Ghostship never touches"
        ));
    }
    Ok(Unit {
        name: listed.to_string(),
        description: description(&raw.description),
        load: state_word(&raw.load),
        active: state_word(&raw.active),
        sub: state_word(&raw.sub),
        since: i64::try_from(raw.since_usec / 1_000_000).unwrap_or(0),
    })
}

/// Whether the unit's `Id` and every one of its `Names` pass the checks.
pub fn alias_ok(raw: &Raw) -> bool {
    unit_allowed(&raw.id) && raw.names.iter().all(|name| unit_allowed(name))
}

/// A unit systemd doesn't have (or has hidden): shown as such, not as an
/// error.
pub fn missing(listed: &str, load: &str) -> Unit {
    Unit {
        name: listed.to_string(),
        description: String::new(),
        load: state_word(load),
        active: "inactive".to_string(),
        sub: "dead".to_string(),
        since: 0,
    }
}

/// Whether units are read now: Bottleship said it knows them this session,
/// the host allows `units`, named some, and gave a bus.
pub fn due(wanted: bool, settings: &Settings) -> bool {
    wanted && settings.allows("units") && !settings.units.is_empty() && settings.systemd.is_some()
}

/// Why an action is refused before the bus is touched, or nothing.
pub fn refusal(settings: &Settings, allowed: &[String], unit: &str) -> Option<String> {
    if !allowed.iter().any(|word| word == "unit_control") {
        return Some("this machine doesn't allow \"unit_control\"".to_string());
    }
    if !unit_allowed(unit) || !settings.units.iter().any(|named| named == unit) {
        return Some("this machine wasn't set up to control that service".to_string());
    }
    if settings.systemd.is_none() {
        return Some(
            "Ghostship needs GHOSTSHIP_SYSTEMD to reach systemd (see the guide)".to_string(),
        );
    }
    None
}

/// The proto action as the one `systemd::act` takes. Exhaustive, so an
/// update can never be made from a unit action.
fn as_container_action(action: UnitAction) -> ghostship_proto::ContainerAction {
    match action {
        UnitAction::Start => ghostship_proto::ContainerAction::Start,
        UnitAction::Stop => ghostship_proto::ContainerAction::Stop,
        UnitAction::Restart => ghostship_proto::ContainerAction::Restart,
    }
}

async fn raw(bus: &Connection, path: &str) -> Result<Raw, String> {
    let unit = proxy(bus, path, UNIT).await?;
    let text = |name: &'static str| {
        let unit = unit.clone();
        async move {
            unit.get_property::<String>(name)
                .await
                .map_err(|e| said(&e))
        }
    };
    Ok(Raw {
        id: text("Id").await?,
        names: unit
            .get_property::<Vec<String>>("Names")
            .await
            .map_err(|e| said(&e))?,
        load: text("LoadState").await?,
        active: text("ActiveState").await?,
        sub: text("SubState").await?,
        since_usec: unit
            .get_property::<u64>("StateChangeTimestamp")
            .await
            .map_err(|e| said(&e))?,
        description: text("Description").await?,
    })
}

/// One listed unit, read (`LoadUnit`, not `GetUnit`: that says "no such unit"
/// for a stopped unit systemd has unloaded).
async fn read_one(bus: &Connection, listed: &str) -> Result<Unit, String> {
    let path = unit_path(bus, listed).await?;
    let found = raw(bus, &path).await?;
    if found.load == "not-found" || found.load == "masked" {
        // Nothing real behind the name: no alias to check.
        return Ok(missing(listed, &found.load));
    }
    to_unit(listed, &found)
}

/// A listed unit that couldn't be read: still in the report, as "unknown", so
/// a flaky read neither hides it nor makes Bottleship raise its alerts again.
pub fn unreadable(listed: &str) -> Unit {
    Unit {
        name: listed.to_string(),
        description: String::new(),
        load: "unknown".to_string(),
        active: "unknown".to_string(),
        sub: "unknown".to_string(),
        since: 0,
    }
}

/// Units whose last read failed and was said on the log: said again only
/// after a good read in between, not every 30 seconds.
static SAID: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(Default::default);

/// Says why a unit couldn't be read, once until it reads well again.
fn say_once(listed: &str, why: Option<&str>) {
    let mut said = SAID
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match why {
        Some(why) => {
            if said.insert(listed.to_string()) {
                eprintln!("The service {listed} couldn't be read: {why}");
            }
        }
        None => {
            said.remove(listed);
        }
    }
}

/// The state of every unit the host named, within a limit. One that can't
/// be read is reported as unknown (and said once on the log).
pub async fn read(settings: &Settings) -> Result<Vec<Unit>, String> {
    let Some(address) = settings.systemd.as_deref() else {
        return Err("no GHOSTSHIP_SYSTEMD".to_string());
    };
    let bus = crate::systemd::connect(address).await?;
    let mut units = Vec::new();
    for listed in settings.units.iter().take(MAX_UNITS) {
        match read_one(&bus, listed).await {
            Ok(unit) => {
                say_once(listed, None);
                units.push(unit);
            }
            Err(why) => {
                say_once(listed, Some(&why));
                units.push(unreadable(listed));
            }
        }
    }
    Ok(units)
}

/// [`read`], never longer than ten seconds.
pub async fn read_within(settings: &Settings) -> Option<Vec<Unit>> {
    match tokio::time::timeout(Duration::from_secs(10), read(settings)).await {
        Ok(Ok(units)) => Some(units),
        Ok(Err(why)) => {
            eprintln!("The services couldn't be read: {why}");
            None
        }
        Err(_) => {
            eprintln!("systemd took too long to answer when reading the services.");
            None
        }
    }
}

/// Why a quadlet's unit mustn't start: it would take a name over from
/// something that isn't its own.
async fn name_taken(
    settings: &Settings,
    bus: &Connection,
    found: &Raw,
) -> Result<Option<String>, String> {
    if !crate::systemd::made_by_quadlet(bus, &found.id).await? {
        return Ok(None);
    }
    let claims: Vec<Claim> = crate::systemd::replaced_names(bus, &found.id)
        .await?
        .into_iter()
        .map(|(pod, name)| Claim {
            by: found.id.clone(),
            pod,
            name,
            units: vec![found.id.clone()],
            project: project_in(&found.description).map(str::to_string),
        })
        .collect();
    let podman = Podman {
        socket: &settings.socket,
    };
    if claims.is_empty() || podman.is_another_engine().await {
        return Ok(None);
    }
    Ok(taken::refusal(&podman, &claims).await)
}

/// Starts, stops or restarts one named unit, after every check, again here
/// (the alias check included).
pub async fn act(
    settings: &Settings,
    allowed: &[String],
    action: UnitAction,
    unit: &str,
) -> Result<String, String> {
    if let Some(why) = refusal(settings, allowed, unit) {
        return Err(why);
    }
    let address = settings.systemd.as_deref().unwrap_or_default();
    let bus = crate::systemd::connect(address).await?;
    let path = unit_path(&bus, unit).await?;
    let found = raw(&bus, &path).await?;
    if found.load == "not-found" || found.load == "masked" {
        return Err(format!("{unit} isn't there to {}", action.word()));
    }
    to_unit(unit, &found)?;
    if action != UnitAction::Stop
        && let Some(why) = name_taken(settings, &bus, &found).await?
    {
        return Err(format!("{unit} wasn't started: {why}"));
    }
    // The checked real name, not the one typed (which may be an alias).
    crate::systemd::act(&bus, &found.id, as_container_action(action))
        .await
        .map_err(|e| e.to_string())?;
    Ok(format!("{} {unit}", action.word()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn settings(allowed: &[&str], units: &[&str]) -> Settings {
        Settings {
            stack_bind_roots: Vec::new(),
            stacks_host: Vec::new(),
            bottleship: String::new(),
            allowed: allowed.iter().map(ToString::to_string).collect(),
            data: std::path::PathBuf::new(),
            proc_dir: std::path::PathBuf::new(),
            sys_dir: std::path::PathBuf::new(),
            disks_dir: std::path::PathBuf::new(),
            journal: std::path::PathBuf::new(),
            system_bus: String::new(),
            socket: String::new(),
            systemd: Some("unix:path=/nonexistent".to_string()),
            subnets: Vec::new(),
            sweep_every: crate::neighbours::SWEEP_SECONDS,
            suricata_eve: None,
            quadlets: Vec::new(),
            compose: Vec::new(),
            ssh_file: None,
            drives_file: None,
            updates_file: None,
            autoupdate_file: None,
            registry_auth: Vec::new(),
            registry_hosts: Vec::new(),
            heartbeat: None,
            units: units.iter().map(ToString::to_string).collect(),
            snmp: Vec::new(),
            checks: Vec::new(),
            stacks: Vec::new(),
            compose_stacks: None,
        }
    }

    fn raw_of(id: &str, names: &[&str]) -> Raw {
        Raw {
            id: id.to_string(),
            names: names.iter().map(ToString::to_string).collect(),
            load: "loaded".into(),
            active: "active".into(),
            sub: "running".into(),
            since_usec: 1_700_000_000_000_000,
            description: "Jellyfin Media Server".into(),
        }
    }

    #[test]
    fn systemds_answer_becomes_a_unit() {
        let unit = to_unit(
            "jellyfin.service",
            &raw_of("jellyfin.service", &["jellyfin.service"]),
        )
        .unwrap();
        assert_eq!(unit.name, "jellyfin.service");
        assert_eq!(
            (unit.load.as_str(), unit.active.as_str(), unit.sub.as_str()),
            ("loaded", "active", "running")
        );
        assert_eq!(unit.since, 1_700_000_000);
        assert_eq!(unit.description, "Jellyfin Media Server");
    }

    #[test]
    fn descriptions_and_states_are_cleaned() {
        let mut raw = raw_of("a.service", &["a.service"]);
        raw.description = format!("long\n{}", "x".repeat(200));
        raw.active = "Active; rm -rf".into();
        raw.since_usec = u64::MAX;
        let unit = to_unit("a.service", &raw).unwrap();
        assert_eq!(unit.description.chars().count(), MAX_DESCRIPTION);
        assert!(!unit.description.contains('\n'));
        assert_eq!(unit.active, "unknown");
        assert!(unit.since > 0);
    }

    #[test]
    fn a_missing_or_masked_unit_is_shown_as_such() {
        let unit = missing("gone.service", "not-found");
        assert_eq!(unit.load, "not-found");
        assert_eq!(missing("m.service", "masked").load, "masked");
    }

    #[test]
    fn an_alias_of_a_denied_unit_is_refused() {
        // On Debian sshd.service is an alias of ssh.service.
        let aliased = raw_of("ssh.service", &["ssh.service", "sshd.service"]);
        assert!(to_unit("sshd.service", &aliased).is_err());
        // A listed, fine-looking name whose Names include a denied one.
        assert!(to_unit("media.service", &aliased).is_err());
        let sneaky = raw_of("media.service", &["media.service", "docker.service"]);
        assert!(to_unit("media.service", &sneaky).is_err());
        assert!(!alias_ok(&sneaky));
    }

    #[test]
    fn a_denied_name_is_refused_even_if_named() {
        let ok = raw_of("docker.service", &["docker.service"]);
        assert!(to_unit("docker.service", &ok).is_err());
    }

    #[test]
    fn actions_are_refused_without_the_word_the_list_or_a_good_name() {
        let named = settings(&["units", "unit_control"], &["jellyfin.service"]);
        let allowed = vec!["units".to_string(), "unit_control".to_string()];
        assert!(refusal(&named, &allowed, "jellyfin.service").is_none());
        // No unit_control.
        assert!(refusal(&named, &["units".to_string()], "jellyfin.service").is_some());
        // Not named by the host.
        assert!(refusal(&named, &allowed, "cron.service").is_some());
        // Denied, even if someone listed it.
        let sneaky = settings(&["unit_control"], &["sshd.service"]);
        assert!(refusal(&sneaky, &allowed, "sshd.service").is_some());
        // No bus.
        let mut nobus = settings(&["unit_control"], &["jellyfin.service"]);
        nobus.systemd = None;
        assert!(refusal(&nobus, &allowed, "jellyfin.service").is_some());
    }

    #[test]
    fn units_are_read_only_after_bottleship_asks_and_the_host_allows() {
        let allowed = settings(&["units"], &["jellyfin.service"]);
        assert!(due(true, &allowed));
        // An older Bottleship never sends UnitsWanted: nothing is read or sent.
        assert!(!due(false, &allowed));
        assert!(!due(true, &settings(&["stats"], &["jellyfin.service"])));
        assert!(!due(true, &settings(&["units"], &[])));
    }

    #[test]
    fn a_unit_action_has_no_update() {
        use ghostship_proto::ContainerAction;
        for action in UnitAction::ALL {
            assert_ne!(as_container_action(action), ContainerAction::Update);
        }
    }

    #[test]
    fn an_unreadable_unit_stays_in_the_report_as_unknown() {
        let unit = unreadable("a.service");
        assert_eq!(unit.active, "unknown");
        assert_eq!(unit.name, "a.service");
    }

    /// Run by hand on a machine with the `ghostship` user, a test unit and
    /// the polkit rule (see docs/GHOSTSHIP.md):
    /// `GHOSTSHIP_LIVE_UNIT=bottleship-test-sleep.service
    ///  GHOSTSHIP_LIVE_BUS=unix:path=/run/dbus/system_bus_socket
    ///  <test binary> --ignored --nocapture units::tests::live_system_bus`
    #[tokio::test]
    #[ignore = "needs a real system bus, a test unit and the polkit rule"]
    async fn live_system_bus() {
        let unit = std::env::var("GHOSTSHIP_LIVE_UNIT").unwrap();
        let bus = std::env::var("GHOSTSHIP_LIVE_BUS").unwrap();
        let mut settings = settings(&["units", "unit_control"], &[&unit]);
        settings.systemd = Some(bus);
        let allowed = settings.allowed.clone();
        let state = |settings: &Settings| {
            let settings = settings.clone();
            let unit = unit.clone();
            async move {
                let units = read(&settings).await.unwrap();
                units.into_iter().find(|u| u.name == unit).unwrap()
            }
        };
        let first = state(&settings).await;
        println!("read: {first:?}");
        assert_eq!(first.active, "active", "start the test unit first");
        println!(
            "stop: {:?}",
            act(&settings, &allowed, UnitAction::Stop, &unit).await
        );
        let stopped = state(&settings).await;
        println!("after stop: {stopped:?}");
        assert_eq!(stopped.active, "inactive");
        println!(
            "start: {:?}",
            act(&settings, &allowed, UnitAction::Start, &unit).await
        );
        let started = state(&settings).await;
        println!("after start: {started:?}");
        assert_eq!(started.active, "active");
        // The state-change time has whole-second granularity.
        tokio::time::sleep(Duration::from_secs(1)).await;
        println!(
            "restart: {:?}",
            act(&settings, &allowed, UnitAction::Restart, &unit).await
        );
        let restarted = state(&settings).await;
        println!("after restart: {restarted:?}");
        assert_eq!(restarted.active, "active");
        assert!(restarted.since > started.since, "a newer since");
        // Not listed: refused by Ghostship, the bus never touched.
        let cron = act(&settings, &allowed, UnitAction::Stop, "cron.service").await;
        println!("cron.service not listed: {cron:?}");
        assert!(cron.is_err());
        // Denied by name even if someone listed it.
        let mut sneaky = settings.clone();
        sneaky.units = vec!["sshd.service".to_string()];
        let ssh = act(&sneaky, &allowed, UnitAction::Stop, "sshd.service").await;
        println!("sshd.service listed but denied: {ssh:?}");
        assert!(ssh.is_err());
        println!("all steps passed");
    }
}
