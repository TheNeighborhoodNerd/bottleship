//! What paired machines let Bottleship show (stage 3, 2026-12-12: features
//! that depend on Ghostship don't show up until a machine is paired). One
//! answer, read once per request into the page shell: the menus, settings
//! search, dashboard tile choices and the page guards all ask it.

use rusqlite::Connection;

use super::Machine;
use ghostship_proto::ALLOW_WORDS;

/// Whether any machine is paired, and which allow words paired machines
/// give between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GhostshipReach {
    /// At least one machine has paired: from its first pairing until it is
    /// removed. Being offline does not unpair it, so nothing flickers when a
    /// machine reboots.
    pub paired: bool,
    /// Bit `i` is `ALLOW_WORDS[i]`, given by at least one paired machine.
    allows: u64,
}

impl GhostshipReach {
    /// Everything paired and allowed: for members, who are never offered
    /// Ghostship's pages anyway, so nothing is read for them.
    pub const ALL: GhostshipReach = GhostshipReach {
        paired: true,
        allows: u64::MAX,
    };

    /// Whether a paired machine allows `word`. Words Bottleship doesn't know
    /// are never allowed.
    pub fn allows(&self, word: &str) -> bool {
        bit(word).is_some_and(|bit| self.allows & bit != 0)
    }

    /// From the machines as listed; ones added but never paired count for
    /// nothing.
    pub fn from_machines(machines: &[Machine]) -> GhostshipReach {
        let mut reach = GhostshipReach::default();
        for machine in machines.iter().filter(|machine| machine.paired) {
            reach.add(machine.allowed.iter().map(String::as_str));
        }
        reach
    }

    fn add<'a>(&mut self, words: impl Iterator<Item = &'a str>) {
        self.paired = true;
        for word in words {
            if let Some(bit) = bit(word) {
                self.allows |= bit;
            }
        }
    }
}

fn bit(word: &str) -> Option<u64> {
    ALLOW_WORDS
        .iter()
        .position(|known| *known == word)
        .and_then(bit_at)
}

/// The bit for `ALLOW_WORDS[place]`: 64 places (2026-12-13; was 32, held
/// only in memory, so nothing stored changes).
fn bit_at(place: usize) -> Option<u64> {
    1u64.checked_shl(u32::try_from(place).ok()?)
}

/// The reach now, from the paired machines' stored allow words (without
/// reading their containers or readings).
pub fn read(db: &Connection) -> rusqlite::Result<GhostshipReach> {
    let mut reach = GhostshipReach::default();
    let mut statement =
        db.prepare("SELECT allowed FROM machines WHERE ghostship_key IS NOT NULL")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    for allowed in rows {
        let allowed: String = allowed?;
        reach.add(allowed.split(','));
    }
    Ok(reach)
}

/// Whether any machine has paired (a machine added whose code was never
/// used has not).
pub fn any_paired(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM machines WHERE ghostship_key IS NOT NULL)",
        [],
        |row| row.get(0),
    )
}

/// Allow words whose use needs a newer Ghostship than the first version,
/// with the feature word that Ghostship's hello lists when it can (stage 3).
/// Allow words not here were always understood, so they never need an
/// update. Feature words are `ghostship_proto`'s `FEATURE_*` constants. One
/// whose Bottleship side is not built yet is added here once it is, with
/// the allow word it needs: [`ghostship_proto::inspect::FEATURE_INSPECT`],
/// [`ghostship_proto::inspect::FEATURE_CONTAINER_STATS`] (2026-12-13).
pub const FEATURE_FOR_ALLOW: &[(&str, &str)] = &[
    ("hostwatch", ghostship_proto::inventory::FEATURE_HOSTWATCH),
    ("services", ghostship_proto::services::FEATURE_SERVICES),
    ("wake", ghostship_proto::services::FEATURE_WAKE),
    ("suricata", ghostship_proto::FEATURE_SECURITY),
    ("units", ghostship_proto::units::FEATURE_UNITS),
    ("unit_control", ghostship_proto::units::FEATURE_UNITS),
    ("inspect", ghostship_proto::inspect::FEATURE_INSPECT),
    ("prune", ghostship_proto::storage::FEATURE_PRUNE),
    ("prune_volumes", ghostship_proto::storage::FEATURE_PRUNE),
    ("pods", ghostship_proto::podman::FEATURE_PODS),
    // Scanopy ports: what devices announce comes with the sweep, the SSH
    // line with the service check, the switch port with `lldp`.
    ("sweep", ghostship_proto::kinds::FEATURE_KINDS),
    ("services", ghostship_proto::services::FEATURE_GREETINGS),
    ("services", ghostship_proto::services::FEATURE_CERTS),
    ("lldp", ghostship_proto::lldp::FEATURE_LLDP),
    ("snmp", ghostship_proto::snmp::FEATURE_SNMP),
    ("identify", ghostship_proto::services::FEATURE_IDENTIFY),
    ("identify", ghostship_proto::apps::FEATURE_APPS),
    // C3: stacks.
    ("stack_read", ghostship_proto::stacks::FEATURE_STACKS),
    ("stack_write", ghostship_proto::stacks::FEATURE_STACK_FILES),
    ("stack_powers", ghostship_proto::stacks::FEATURE_STACK_FILES),
    ("app_files", ghostship_proto::app_files::FEATURE_APP_FILES),
    ("import_files", ghostship_proto::import_files::FEATURE),
    // S4: the virtual machines of a libvirt host.
    ("vms", ghostship_proto::vms::FEATURE_VMS),
    // P3 Scan: "Scan now" and the runs' history.
    ("sweep", ghostship_proto::scan::FEATURE_SCAN),
];

/// Whether the machine's Ghostship did not list `feature` in its hello (an
/// older one): requests needing it are never sent.
pub fn lacks_feature(machine: &Machine, feature: &str) -> bool {
    !machine.features.iter().any(|word| word == feature)
}

/// The allow words this machine gives whose feature its Ghostship did not
/// say it has: it needs an update to use them. In [`FEATURE_FOR_ALLOW`]'s
/// order, each word once however many of its features are missing.
pub fn needs_update(machine: &Machine) -> Vec<&'static str> {
    let mut words: Vec<&'static str> = Vec::new();
    for (allow, feature) in FEATURE_FOR_ALLOW {
        if machine.allowed.iter().any(|word| word == allow)
            && !machine.features.iter().any(|word| word == feature)
            && !words.contains(allow)
        {
            words.push(allow);
        }
    }
    words
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn machine(paired: bool, allowed: &[&str]) -> Machine {
        Machine {
            id: "m".into(),
            name: "box".into(),
            paired,
            hostname: String::new(),
            version: String::new(),
            os: String::new(),
            arch: String::new(),
            allowed: allowed.iter().map(|word| (*word).to_string()).collect(),
            made_at: 0,
            paired_at: paired.then_some(0),
            last_seen: None,
            containers: Vec::new(),
            containers_at: None,
            containers_problem: None,
            containers_problem_facts: None,
            unlocked_until: None,
            watcher: false,
            reach: String::new(),
            features: Vec::new(),
        }
    }

    #[test]
    fn lacks_feature_for_an_old_ghostship() {
        let mut old = machine(true, &["inspect", "pods"]);
        assert!(lacks_feature(
            &old,
            ghostship_proto::inspect::FEATURE_INSPECT
        ));
        assert_eq!(needs_update(&old), ["inspect", "pods"]);
        old.features = vec!["inspect".into(), "pods".into()];
        assert!(!lacks_feature(
            &old,
            ghostship_proto::inspect::FEATURE_INSPECT
        ));
        assert!(needs_update(&old).is_empty());
    }

    #[test]
    fn nothing_added_is_not_paired() {
        let reach = GhostshipReach::from_machines(&[]);
        assert_eq!(reach, GhostshipReach::default());
        assert!(!reach.paired && !reach.allows("containers"));
    }

    #[test]
    fn added_but_never_paired_counts_for_nothing() {
        let reach = GhostshipReach::from_machines(&[machine(false, &["containers"])]);
        assert!(!reach.paired && !reach.allows("containers"));
    }

    #[test]
    fn offline_paired_machine_still_counts() {
        // `last_seen: None`: never heard from since pairing, or long offline.
        let reach = GhostshipReach::from_machines(&[machine(true, &["containers"])]);
        assert!(reach.paired && reach.allows("containers"));
    }

    #[test]
    fn allows_is_the_union_of_paired_machines() {
        let reach = GhostshipReach::from_machines(&[
            machine(true, &["containers"]),
            machine(true, &["logs"]),
            machine(false, &["suricata"]),
        ]);
        assert!(reach.allows("containers") && reach.allows("logs"));
        assert!(!reach.allows("suricata"));
    }

    #[test]
    fn places_past_32_have_their_own_bits() {
        let bits: Vec<u64> = (0..64).filter_map(bit_at).collect();
        assert_eq!(bits.len(), 64);
        for (n, one) in bits.iter().enumerate() {
            assert_eq!(one.count_ones(), 1);
            assert!(!bits[n + 1..].contains(one));
        }
        assert_eq!(bit_at(64), None);
        assert!(ALLOW_WORDS.len() <= 64);
    }

    #[test]
    fn unknown_words_are_ignored() {
        let reach = GhostshipReach::from_machines(&[machine(true, &["containers", "flying"])]);
        assert!(reach.allows("containers") && !reach.allows("flying") && !reach.allows(""));
    }

    #[test]
    fn all_allows_every_known_word() {
        assert!(
            ALLOW_WORDS
                .iter()
                .all(|word| GhostshipReach::ALL.allows(word))
        );
        const { assert!(GhostshipReach::ALL.paired) };
    }

    #[test]
    fn old_ghostship_needs_no_update_for_first_words() {
        let old = machine(
            true,
            &["containers", "start", "logs", "update", "stats", "devices"],
        );
        assert!(needs_update(&old).is_empty());
    }

    #[test]
    fn missing_feature_is_named() {
        let mut box_ = machine(true, &["hostwatch", "suricata", "units", "unit_control"]);
        box_.features = vec!["hostwatch".into(), "units".into()];
        assert_eq!(needs_update(&box_), ["suricata"]);
        box_.features.clear();
        assert_eq!(
            needs_update(&box_),
            ["hostwatch", "suricata", "units", "unit_control"]
        );
    }

    #[test]
    fn a_word_needing_several_features_is_named_once() {
        let mut box_ = machine(true, &["services"]);
        box_.features = vec![ghostship_proto::services::FEATURE_SERVICES.into()];
        assert_eq!(needs_update(&box_), ["services"]);
        box_.features.clear();
        assert_eq!(needs_update(&box_), ["services"]);
        // A Ghostship that lists the certificate feature too is current.
        box_.features = [
            ghostship_proto::services::FEATURE_SERVICES,
            ghostship_proto::services::FEATURE_GREETINGS,
            ghostship_proto::services::FEATURE_IDENTIFY,
            ghostship_proto::services::FEATURE_CERTS,
        ]
        .map(String::from)
        .to_vec();
        assert!(needs_update(&box_).is_empty());
    }

    #[test]
    fn read_matches_the_listed_machines() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        assert_eq!(read(&db).unwrap(), GhostshipReach::default());
        assert!(!any_paired(&db).unwrap());
        db.execute(
            "INSERT INTO machines (id, name, made_at, allowed) VALUES ('machine-a', 'added', 0, 'containers')",
            [],
        )
        .unwrap();
        // Added, never paired: still nothing.
        assert!(!any_paired(&db).unwrap() && !read(&db).unwrap().paired);
        db.execute(
            "INSERT INTO machines (id, name, made_at, allowed, ghostship_key)
             VALUES ('machine-b', 'paired', 0, 'stats,logs', randomblob(32))",
            [],
        )
        .unwrap();
        let reach = read(&db).unwrap();
        assert!(any_paired(&db).unwrap() && reach.paired);
        assert!(reach.allows("logs") && !reach.allows("containers"));
        assert_eq!(
            reach,
            GhostshipReach::from_machines(&super::super::list(&db).unwrap())
        );
    }
}
