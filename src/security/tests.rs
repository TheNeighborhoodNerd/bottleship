#![allow(clippy::unwrap_used)]
use super::*;

const NOW: i64 = 1_800_000_000;

fn db() -> (Connection, String) {
    let mut db = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut db).unwrap();
    let (machine, _) = crate::machines::add(&db, "Media server", 1)
        .unwrap()
        .unwrap();
    (db, machine)
}

/// One report from Ghostship, as `crate::machines` stores it: the alerts'
/// rows (rule, severity, source address), then what 50b does after.
fn report(db: &Connection, machine: &str, alerts: &[(i64, i64, Option<&str>)], now: i64) {
    let before = before(db, machine).unwrap();
    for (rule, severity, src) in alerts {
        db.execute(
            "INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at,
                 signature_id, signature, category, severity, proto, src_ip, in_iface)
             VALUES (?1, 'alert', ?2, ?2, ?2, ?3, ?4, '', ?5, 'TCP', ?6, 'eth0')",
            rusqlite::params![machine, now, rule, format!("ET test {rule}"), severity, src],
        )
        .unwrap();
    }
    after_report(db, machine, &before, now).unwrap();
}

fn report_health(db: &Connection, machine: &str, stopped: bool, now: i64) {
    let before = before(db, machine).unwrap();
    db.execute(
        "INSERT INTO suricata_health (machine_id, at, stopped, quiet_seconds, packets,
             kernel_drops, capture_drops)
         VALUES (?1, ?2, ?3, 0, 100, 0, 0)
         ON CONFLICT (machine_id) DO UPDATE SET at = ?2, stopped = ?3",
        (machine, now, stopped),
    )
    .unwrap();
    after_report(db, machine, &before, now).unwrap();
}

/// The events waiting, oldest first: kind and subject.
fn told(db: &Connection) -> Vec<(String, String)> {
    db.prepare("SELECT kind, subject FROM event_outbox ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn rows(db: &Connection) -> Vec<(i64, i64)> {
    db.prepare("SELECT signature_id, times FROM security_alerts ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn only_alerts_at_or_above_the_floor_are_sent_and_all_are_listed() {
    let (db, machine) = db();
    assert_eq!(floor(&db).unwrap(), Floor::High, "high only by default");
    report(
        &db,
        &machine,
        &[
            (1, 1, Some("203.0.113.5")),
            (2, 2, Some("203.0.113.5")),
            (3, 3, Some("203.0.113.5")),
            (4, 0, None),
        ],
        NOW,
    );
    let sent = told(&db);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, "intrusion_alert");
    assert_eq!(
        sent[0].1,
        "Suricata flagged a high-severity alert on Media server. See Settings, Security."
    );
    assert_eq!(recent(&db, None).unwrap().len(), 4, "everything is listed");

    set_floor(&db, Floor::Medium).unwrap();
    report(&db, &machine, &[(5, 2, None), (6, 3, None)], NOW + 1);
    assert_eq!(told(&db).len(), 2);
    set_floor(&db, Floor::Everything).unwrap();
    report(&db, &machine, &[(7, 0, None), (8, 4, None)], NOW + 2);
    assert_eq!(told(&db).len(), 4);
    assert!(Floor::Low.includes(3) && !Floor::Low.includes(4) && !Floor::Low.includes(0));
}

#[test]
fn a_repeat_within_the_hour_is_counted_not_sent_again() {
    let (db, machine) = db();
    report(&db, &machine, &[(1, 1, Some("203.0.113.5"))], NOW);
    // Ghostship restarted and sent it again; another source is new.
    report(
        &db,
        &machine,
        &[(1, 1, Some("203.0.113.5")), (1, 1, Some("203.0.113.6"))],
        NOW + 600,
    );
    assert_eq!(rows(&db), [(1, 2), (1, 1)]);
    assert_eq!(told(&db).len(), 2, "one for each source");
    let last: i64 = db
        .query_row(
            "SELECT last_at FROM security_alerts ORDER BY id LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(last, NOW + 600);
    // After the hour: a new row, and sent again.
    report(&db, &machine, &[(1, 1, Some("203.0.113.5"))], NOW + 3700);
    assert_eq!(rows(&db).len(), 3);
    assert_eq!(told(&db).len(), 3);
}

#[test]
fn a_mute_stops_alerts_until_it_ends_and_rows_are_still_kept() {
    let (db, machine) = db();
    assert!(
        mute(
            &db,
            MuteWhat::Rule,
            "1",
            "ET test 1",
            MuteFor::Day,
            "our backup",
            NOW
        )
        .unwrap()
    );
    report(&db, &machine, &[(1, 1, Some("203.0.113.5"))], NOW);
    assert!(told(&db).is_empty());
    assert_eq!(rows(&db).len(), 1);
    assert_eq!(mutes(&db, NOW).unwrap().len(), 1);
    // A day later the mute is over.
    let later = NOW + 24 * 60 * 60 + 1;
    assert!(mutes(&db, later).unwrap().is_empty());
    report(&db, &machine, &[(1, 1, Some("203.0.113.5"))], later);
    assert_eq!(told(&db).len(), 1);
    // And gone from the table, after the hourly tidy.
    tidy(&db, later).unwrap();
    let left: i64 = db
        .query_row("SELECT count(*) FROM security_mutes", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, 0);
    // For good: never ends.
    assert!(
        mute(
            &db,
            MuteWhat::Address,
            "203.0.113.9",
            "203.0.113.9",
            MuteFor::Good,
            "x",
            NOW
        )
        .unwrap()
    );
    report(
        &db,
        &machine,
        &[(2, 1, Some("203.0.113.9"))],
        later + 10_000_000,
    );
    assert_eq!(told(&db).len(), 1);
    // A reason too long is refused.
    let long = "x".repeat(MAX_REASON_CHARS + 1);
    assert!(!mute(&db, MuteWhat::Rule, "3", "", MuteFor::Week, &long, NOW).unwrap());
}

#[test]
fn a_device_is_muted_by_its_name_on_the_network_map_for_every_address() {
    let (db, machine) = db();
    db.execute(
        "INSERT INTO network_devices (mac, name, first_seen, last_seen)
         VALUES ('02:00:00:00:00:01', 'Living room TV', 1, 1)",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO network_seen (mac, source, ips, seen)
         VALUES ('02:00:00:00:00:01', 'machine:' || ?1, '192.168.1.30 192.168.1.31', 1)",
        [&machine],
    )
    .unwrap();
    let names = names(&db).unwrap();
    assert_eq!(
        names.get("192.168.1.31").and_then(|n| n.name.as_deref()),
        Some("Living room TV")
    );
    report(&db, &machine, &[(1, 1, Some("192.168.1.30"))], NOW);
    assert_eq!(told(&db).len(), 1);
    assert!(
        mute(
            &db,
            MuteWhat::Device,
            "02:00:00:00:00:01",
            "Living room TV",
            MuteFor::Week,
            "it scans for printers",
            NOW
        )
        .unwrap()
    );
    report(&db, &machine, &[(2, 1, Some("192.168.1.31"))], NOW + 1);
    assert_eq!(told(&db).len(), 1, "muted by its device");
}

/// A muted device with one extra address reported for it; whether an alert
/// about that address is dropped (#216).
fn muted_device_alert_dropped_for(extra: &str) -> bool {
    let (db, machine) = db();
    db.execute(
        "INSERT INTO network_devices (mac, name, first_seen, last_seen)
         VALUES ('02:00:00:00:00:01', 'Living room TV', 1, 1)",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO network_seen (mac, source, ips, seen)
         VALUES ('02:00:00:00:00:01', 'machine:' || ?1, '192.168.1.30 ' || ?2, 1)",
        (&machine, extra),
    )
    .unwrap();
    assert!(
        mute(
            &db,
            MuteWhat::Device,
            "02:00:00:00:00:01",
            "Living room TV",
            MuteFor::Week,
            "it scans for printers",
            NOW
        )
        .unwrap()
    );
    report(&db, &machine, &[(2, 1, Some(extra))], NOW + 1);
    told(&db).is_empty()
}

#[test]
fn a_global_ipv6_address_never_mutes_an_alert_but_a_unique_local_one_does() {
    assert!(
        !muted_device_alert_dropped_for("2001:db8::1"),
        "a global address is not resolved to the muted device"
    );
    assert!(
        muted_device_alert_dropped_for("fd00::1"),
        "a unique local address is"
    );
}

#[test]
fn at_most_ten_intrusion_alerts_go_out_an_hour() {
    let (db, machine) = db();
    let (other, _) = crate::machines::add(&db, "Other", 1).unwrap().unwrap();
    let many: Vec<(i64, i64, Option<&str>)> = (1..=15).map(|rule| (rule, 1, None)).collect();
    // One machine gets at most half of the hour's ten (#218).
    report(&db, &machine, &many, NOW);
    assert_eq!(told(&db).len(), 5, "half for one machine");
    report(&db, &other, &many, NOW);
    let sent = told(&db);
    assert_eq!(sent.len(), 10);
    assert!(sent[9].1.ends_with(HELD_NOTE), "{}", sent[9].1);
    assert_eq!(rows(&db).len(), 30, "all listed");
    report(&db, &machine, &[(99, 1, None)], NOW + 3600);
    assert_eq!(told(&db).len(), 11, "the next hour");
}

#[test]
fn suricata_stopping_and_coming_back_is_told_once_each() {
    let (db, machine) = db();
    report_health(&db, &machine, false, NOW);
    assert!(told(&db).is_empty());
    report_health(&db, &machine, true, NOW + 60);
    report_health(&db, &machine, true, NOW + 120);
    report_health(&db, &machine, false, NOW + 180);
    let kinds: Vec<String> = told(&db).into_iter().map(|(kind, _)| kind).collect();
    assert_eq!(kinds, ["suricata_stopped", "suricata_back"]);
    assert_eq!(told(&db)[0].1, "Media server");
}

#[test]
fn after_30_days_alerts_become_counts_per_rule_and_device() {
    let (db, machine) = db();
    report(&db, &machine, &[(1, 1, Some("203.0.113.5"))], NOW);
    report(&db, &machine, &[(1, 1, Some("203.0.113.5"))], NOW + 600);
    report(&db, &machine, &[(1, 1, Some("203.0.113.5"))], NOW + 7200);
    report(&db, &machine, &[(2, 2, None)], NOW + 7200);
    let before_fold = by_rule(&db, None).unwrap();
    // Each report doesn't fold: the hourly tidy does, for every machine.
    report(&db, &machine, &[], NOW + 7200 + KEEP_SECONDS + 1);
    assert_eq!(rows(&db).len(), 3);
    tidy(&db, NOW + 7200 + KEEP_SECONDS + 1).unwrap();
    assert!(rows(&db).is_empty(), "the alerts themselves are gone");
    let counts: Vec<(i64, String, i64, i64, i64)> = db
        .prepare(
            "SELECT signature_id, src_ip, times, first_at, last_at FROM security_alert_counts
              ORDER BY signature_id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        counts,
        [
            (1, "203.0.113.5".to_string(), 3, NOW, NOW + 7200),
            (2, String::new(), 1, NOW + 7200, NOW + 7200)
        ]
    );
    // The views by rule and device still count them.
    assert_eq!(by_rule(&db, None).unwrap(), before_fold);
    let devices = by_device(&db, None).unwrap();
    assert_eq!(devices.len(), 2);
    assert!(devices.iter().any(|d| d.src_ip.is_none() && d.times == 1));
    // Folding again adds, never replaces.
    report(
        &db,
        &machine,
        &[(1, 1, Some("203.0.113.5"))],
        NOW + 2 * KEEP_SECONDS,
    );
    tidy(&db, NOW + 3 * KEEP_SECONDS + 1).unwrap();
    let times: i64 = db
        .query_row(
            "SELECT times FROM security_alert_counts WHERE signature_id = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(times, 4);
}

#[test]
fn health_warns_past_one_percent_dropped_and_week_old_rules() {
    let (db, machine) = db();
    db.execute(
        "INSERT INTO suricata_health (machine_id, at, stopped, quiet_seconds, packets,
             kernel_drops, capture_drops, rules_loaded, rules_age)
         VALUES (?1, ?2, 0, 0, 1000, 8, 4, 40000, ?3)",
        (&machine, NOW, RULES_OLD_SECONDS - 100),
    )
    .unwrap();
    let shown = health(&db, NOW).unwrap();
    assert!(shown[0].drops_warning(), "1.2 %");
    assert!(!shown[0].rules_warning());
    // A little later the same rules are over a week old.
    let later = health(&db, NOW + 200).unwrap();
    assert!(later[0].rules_warning());
}

#[test]
fn suricatas_events_are_never_for_plugins_or_programs() {
    for kind in [
        EventKind::IntrusionAlert,
        EventKind::SuricataStopped,
        EventKind::SuricataBack,
    ] {
        assert!(kind.is_admins_only());
        assert!(crate::plugins::PRIVATE_EVENTS.contains(&kind));
        let value = ["hear_events:", kind.key()].concat();
        assert_eq!(crate::tokens::grant_from_value(&value), None, "{value}");
    }
    assert!(crate::tokens::grant_from_value("hear_events:app_down").is_some());
}

/// The migration keeps what waits in the outbox and takes the new kinds.
#[test]
fn the_migration_keeps_the_outbox() {
    let mut db = Connection::open_in_memory().unwrap();
    crate::db::migrate_to(&mut db, 66).unwrap();
    db.execute(
        "INSERT INTO event_outbox (kind, subject, at) VALUES ('heartbeat_late', 'backup', 7)",
        [],
    )
    .unwrap();
    assert!(
        db.execute(
            "INSERT INTO event_outbox (kind, subject, at) VALUES ('intrusion_alert', 'x', 8)",
            [],
        )
        .is_err()
    );
    crate::db::migrate(&mut db).unwrap();
    for kind in ["intrusion_alert", "suricata_stopped", "suricata_back"] {
        db.execute(
            "INSERT INTO event_outbox (kind, subject, at) VALUES (?1, 'x', 8)",
            [kind],
        )
        .unwrap();
    }
    assert_eq!(told(&db)[0], ("heartbeat_late".into(), "backup".into()));
    assert_eq!(floor(&db).unwrap(), Floor::High);
}

#[test]
fn a_notification_names_no_rule_and_no_address() {
    let (db, machine) = db();
    db.execute(
        "INSERT INTO network_devices (mac, name, first_seen, last_seen)
         VALUES ('02:00:00:00:00:01', 'Living room TV', 1, 1)",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO network_seen (mac, source, ips, seen)
         VALUES ('02:00:00:00:00:01', 'machine:' || ?1, '192.168.1.30', 1)",
        [&machine],
    )
    .unwrap();
    let before = before(&db, &machine).unwrap();
    db.execute(
        "INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at,
             signature_id, signature, category, severity, proto, src_ip, in_iface)
         VALUES (?1, 'alert', 1, ?2, ?2, 7, '<b>ET</b> https://evil.example @everyone',
             'Trojan-xyz', 1, 'TCP', '192.168.1.30', 'eth0')",
        (&machine, NOW),
    )
    .unwrap();
    after_report(&db, &machine, &before, NOW).unwrap();
    let sent = told(&db);
    assert_eq!(sent.len(), 1);
    let subject = &sent[0].1;
    for leak in ["ET", "evil", "@", "<", "192.168", "Living room", "Trojan"] {
        assert!(!subject.contains(leak), "{leak} in {subject}");
    }
    assert!(subject.contains("Media server"), "{subject}");
}

#[test]
fn past_100000_alerts_a_machine_keeps_the_newest_and_says_so_once() {
    let (db, machine) = db();
    // MAX_ROWS - 1 old alerts, quietly.
    db.execute(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?2)
         INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at,
             signature_id, signature, category, severity, proto, src_ip, in_iface)
         SELECT ?1, 'alert', i, i, i, 5, 'old', '', 3, 'TCP', '203.0.113.5', 'eth0' FROM n",
        rusqlite::params![machine, MAX_ROWS - 1],
    )
    .unwrap();
    report(&db, &machine, &[(6, 3, None), (7, 3, None)], NOW);
    let count = |db: &Connection| -> i64 {
        db.query_row("SELECT count(*) FROM security_alerts", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(count(&db), MAX_ROWS);
    let sent = told(&db);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].1.contains("reached 100000"), "{}", sent[0].1);
    assert_eq!(full(&db).unwrap(), ["Media server"]);
    // The oldest became a count; the newest are kept.
    let folded: i64 = db
        .query_row(
            "SELECT times FROM security_alert_counts WHERE signature_id = 5",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(folded, 1);
    assert_eq!(rows(&db).iter().filter(|(rule, _)| *rule > 5).count(), 2);
    // Told once only.
    report(&db, &machine, &[(8, 3, None)], NOW + 1);
    assert_eq!(count(&db), MAX_ROWS);
    assert_eq!(told(&db).len(), 1);
}

/// Review of 50b: anomalies are all rule 0, so they are told apart by name
/// everywhere: repeats, the view by rule, counts and mutes.
#[test]
fn anomalies_are_told_apart_by_name() {
    let (db, machine) = db();
    let anomaly = |db: &Connection, name: &str, at: i64| {
        let before = before(db, &machine).unwrap();
        db.execute(
            "INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at,
                 signature_id, signature, category, severity, proto, src_ip, in_iface)
             VALUES (?1, 'anomaly', ?2, ?2, ?2, 0, ?3, '', 0, 'UDP', '192.168.104.9', 'eth0')",
            rusqlite::params![machine, at, name],
        )
        .unwrap();
        after_report(db, &machine, &before, at).unwrap();
    };
    anomaly(&db, "decoder.a", NOW);
    anomaly(&db, "decoder.b", NOW + 1);
    anomaly(&db, "decoder.a", NOW + 2);
    assert_eq!(rows(&db), [(0, 2), (0, 1)]);
    let rules = by_rule(&db, None).unwrap();
    assert_eq!(rules.len(), 2, "{rules:?}");
    tidy(&db, NOW + KEEP_SECONDS + 10).unwrap();
    let counts: i64 = db
        .query_row("SELECT count(*) FROM security_alert_counts", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(counts, 2);
    assert_eq!(by_rule(&db, None).unwrap(), rules);
    // Muting one anomaly leaves the other.
    set_floor(&db, Floor::Everything).unwrap();
    let key = rule_key(0, "decoder.a");
    assert!(
        mute(
            &db,
            MuteWhat::Rule,
            &key,
            "decoder.a",
            MuteFor::Good,
            "x",
            NOW
        )
        .unwrap()
    );
    let later = NOW + KEEP_SECONDS + 100;
    anomaly(&db, "decoder.a", later);
    anomaly(&db, "decoder.b", later + 1);
    assert_eq!(told(&db).len(), 1);
}

#[test]
fn an_alert_from_a_clock_stepped_back_is_not_a_repeat() {
    let (db, machine) = db();
    report(&db, &machine, &[(1, 1, Some("203.0.113.5"))], NOW);
    // The clock is now 10 minutes behind the first alert.
    report(&db, &machine, &[(1, 1, Some("203.0.113.5"))], NOW - 600);
    assert_eq!(rows(&db), [(1, 1), (1, 1)]);
}

#[test]
fn a_muted_device_is_muted_at_either_end() {
    let (db, machine) = db();
    assert!(
        mute(
            &db,
            MuteWhat::Address,
            "192.168.1.10",
            "192.168.1.10",
            MuteFor::Good,
            "x",
            NOW
        )
        .unwrap()
    );
    let before = before(&db, &machine).unwrap();
    db.execute(
        "INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at,
             signature_id, signature, category, severity, proto, src_ip, dest_ip, in_iface)
         VALUES (?1, 'alert', 1, ?2, ?2, 3, 'ET x', '', 1, 'TCP', '203.0.113.5',
             '192.168.1.10', 'eth0')",
        (&machine, NOW),
    )
    .unwrap();
    after_report(&db, &machine, &before, NOW).unwrap();
    assert!(told(&db).is_empty(), "muted as the destination");
}

#[test]
fn counts_go_after_a_year_and_past_the_limit_lose_their_address() {
    let (db, machine) = db();
    // MAX_COUNT_ROWS + 5 counts, each from its own address, oldest first.
    db.execute(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?2)
         INSERT INTO security_alert_counts (machine_id, signature_id, signature, severity,
             src_ip, times, first_at, last_at)
         SELECT ?1, 5, 'ET five', 2, '10.' || (i / 65536) || '.' || (i / 256 % 256) || '.'
                || (i % 256), 2, ?3 + i, ?3 + i FROM n",
        rusqlite::params![machine, MAX_COUNT_ROWS + 5, NOW],
    )
    .unwrap();
    // And one from over a year ago.
    db.execute(
        "INSERT INTO security_alert_counts (machine_id, signature_id, signature, severity,
             src_ip, times, first_at, last_at)
         VALUES (?1, 6, 'ET old', 2, '', 1, 1, 1)",
        [&machine],
    )
    .unwrap();
    let total = |db: &Connection| -> (i64, i64) {
        db.query_row(
            "SELECT count(*), sum(times) FROM security_alert_counts",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    };
    tidy(&db, NOW + COUNTS_KEEP_SECONDS).unwrap();
    let (rows, times) = total(&db);
    assert!(rows <= MAX_COUNT_ROWS, "{rows}");
    assert_eq!(
        times,
        2 * (MAX_COUNT_ROWS + 5),
        "nothing lost but the old one"
    );
    let without: i64 = db
        .query_row(
            "SELECT times FROM security_alert_counts WHERE src_ip = '' AND signature_id = 5",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(without, 2 * 6, "the oldest six, with no address");
}

#[test]
fn a_count_keeps_the_newest_name_of_its_rule() {
    let (db, machine) = db();
    for (at, name) in [(NOW + 7200, "ET new name"), (NOW, "ET old name")] {
        db.execute(
            "INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at,
                 signature_id, signature, category, severity, proto, in_iface)
             VALUES (?1, 'alert', 1, ?2, ?2, 8, ?3, '', 1, 'TCP', 'eth0')",
            rusqlite::params![machine, at, name],
        )
        .unwrap();
    }
    tidy(&db, NOW + 7200 + KEEP_SECONDS + 1).unwrap();
    let name: String = db
        .query_row(
            "SELECT signature FROM security_alert_counts WHERE signature_id = 8",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(name, "ET new name");
    assert_eq!(rule_name(&db, 8).unwrap().as_deref(), Some("ET new name"));
}

#[test]
fn a_co_admins_words_for_the_admin_name_nothing_from_the_page() {
    let words = co_admin_words("kit", &mute_action(MuteWhat::Device, MuteFor::Week));
    assert_eq!(
        words,
        "kit changed the Security page (muted a device for a week). See the activity log."
    );
    assert!(clean_reason("a\u{202e}b\u{200b}c").eq("abc"));
}

/// One alert to a port, as Ghostship's report leaves it.
fn to_port(db: &Connection, machine: &str, src: Option<&str>, port: i64, times: i64, at: i64) {
    db.execute(
        "INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at, times,
             signature_id, signature, category, severity, proto, src_ip, src_port, dest_ip,
             dest_port, in_iface)
         VALUES (?1, 'alert', ?2, ?2, ?2, ?3, 2001, 'ET scan', '', 2, 'TCP', ?4, 40000,
             '192.168.1.10', ?5, 'eth0')",
        rusqlite::params![machine, at, times, src, port],
    )
    .unwrap();
}

fn health_row(db: &Connection, machine: &str) {
    db.execute(
        "INSERT INTO suricata_health (machine_id, at, stopped, quiet_seconds, packets,
             kernel_drops, capture_drops)
         VALUES (?1, ?2, 0, 0, 100, 0, 0)",
        (machine, NOW),
    )
    .unwrap();
}

/// #75: the open door's summary counts the machine's own alerts to that
/// port in the last 30 days, by device, with the network map's names.
#[test]
fn an_open_doors_summary_counts_that_ports_alerts_by_device() {
    let (db, machine) = db();
    let (other, _) = crate::machines::add(&db, "Other", 1).unwrap().unwrap();
    // Not watched yet: nothing to say.
    assert_eq!(
        open_door(&db, &machine, 8989, &HashMap::new(), NOW).unwrap(),
        None
    );
    health_row(&db, &machine);
    assert_eq!(
        open_door(&db, &machine, 8989, &HashMap::new(), NOW).unwrap(),
        Some(OpenDoor {
            times: 0,
            devices: 0,
            top: Vec::new(),
            last_at: None
        }),
        "watched, nothing flagged"
    );
    // The TV has two addresses on the network map: one device.
    db.execute(
        "INSERT INTO network_devices (mac, name, first_seen, last_seen)
         VALUES ('02:00:00:00:00:01', '<b>TV</b>', ?1, ?1)",
        [NOW],
    )
    .unwrap();
    db.execute(
        "INSERT INTO network_seen (mac, source, ips, seen)
         VALUES ('02:00:00:00:00:01', 'machine:' || ?1, '192.168.1.30 192.168.1.31', ?2)",
        (&machine, NOW),
    )
    .unwrap();
    to_port(&db, &machine, Some("192.168.1.30"), 8989, 3, NOW - 60);
    to_port(&db, &machine, Some("192.168.1.31"), 8989, 2, NOW - 30);
    to_port(&db, &machine, Some("203.0.113.9"), 8989, 1, NOW - 10);
    to_port(&db, &machine, Some("203.0.113.8"), 8989, 1, NOW - 20);
    to_port(&db, &machine, Some("203.0.113.7"), 8989, 1, NOW - 40);
    to_port(&db, &machine, None, 8989, 4, NOW - 5);
    // Not counted: another port, another machine, older than 30 days.
    to_port(&db, &machine, Some("192.168.1.30"), 22, 9, NOW);
    to_port(&db, &other, Some("192.168.1.30"), 8989, 9, NOW);
    to_port(
        &db,
        &machine,
        Some("192.168.1.30"),
        8989,
        9,
        NOW - KEEP_SECONDS - 1,
    );
    let names = names(&db).unwrap();
    let door = open_door(&db, &machine, 8989, &names, NOW)
        .unwrap()
        .unwrap();
    assert_eq!(door.times, 3 + 2 + 1 + 1 + 1 + 4);
    assert_eq!(door.devices, 4, "the TV once, three addresses");
    assert_eq!(door.last_at, Some(NOW - 5));
    assert_eq!(door.top.len(), DOOR_TOP);
    assert_eq!(door.top[0].name.as_deref(), Some("<b>TV</b>"));
    assert_eq!(door.top[0].times, 5);
    // Then by the latest.
    assert_eq!(door.top[1].ip, "203.0.113.9");
    assert_eq!(door.top[1].name, None);
    assert_eq!(door.top[2].ip, "203.0.113.8");

    // Folded into counts (they have no port), the old one is gone and
    // nothing else changes.
    tidy(&db, NOW).unwrap();
    assert_eq!(
        open_door(&db, &machine, 8989, &names, NOW).unwrap(),
        Some(door)
    );
}

/// #75: the Security page's port filter.
#[test]
fn the_lists_can_be_filtered_to_one_port() {
    let (db, machine) = db();
    to_port(&db, &machine, Some("203.0.113.9"), 8989, 1, NOW);
    to_port(&db, &machine, Some("203.0.113.8"), 22, 1, NOW);
    // An old one to 8989, folded: a count, with no port.
    to_port(
        &db,
        &machine,
        Some("203.0.113.7"),
        8989,
        1,
        NOW - KEEP_SECONDS - 10,
    );
    tidy(&db, NOW).unwrap();
    assert_eq!(recent(&db, None).unwrap().len(), 2);
    let only = recent(&db, Some(8989)).unwrap();
    assert_eq!(only.len(), 1);
    assert_eq!(only[0].dest_port, Some(8989));
    assert!(recent(&db, Some(443)).unwrap().is_empty());
    assert_eq!(by_rule(&db, None).unwrap()[0].times, 3, "counts too");
    assert_eq!(by_rule(&db, Some(8989)).unwrap()[0].times, 1, "no counts");
    assert_eq!(by_device(&db, None).unwrap().len(), 3);
    let devices = by_device(&db, Some(22)).unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].src_ip.as_deref(), Some("203.0.113.8"));

    assert_eq!(parse_port("8989"), Some(8989));
    assert_eq!(parse_port(" 22 "), Some(22));
    for bad in ["", "0", "65536", "-1", "80x", "8.5", "1e3"] {
        assert_eq!(parse_port(bad), None, "{bad}");
    }
}

/// #81: with the machine's own addresses known, only alerts aimed at one of
/// them count: not its own outgoing connections to that port number, nor
/// (on a mirror port) other devices' traffic.
#[test]
fn an_open_door_counts_only_alerts_aimed_at_the_machine() {
    let (db, machine) = db();
    health_row(&db, &machine);
    to_port(&db, &machine, Some("203.0.113.9"), 443, 2, NOW - 10);
    // Its own outgoing connection to some site's port 443.
    db.execute(
        "INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at, times,
             signature_id, signature, category, severity, proto, src_ip, src_port, dest_ip,
             dest_port, in_iface)
         VALUES (?1, 'alert', ?2, ?2, ?2, 5, 2001, 'ET policy', '', 2, 'TCP', '192.168.1.10',
             40000, '198.51.100.4', 443, 'eth0')",
        rusqlite::params![machine, NOW - 5],
    )
    .unwrap();
    // Another device's traffic seen on a mirror port.
    db.execute(
        "INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at, times,
             signature_id, signature, category, severity, proto, src_ip, src_port, dest_ip,
             dest_port, in_iface)
         VALUES (?1, 'alert', ?2, ?2, ?2, 7, 2001, 'ET scan', '', 2, 'TCP', '203.0.113.5',
             40000, '192.168.1.77', 443, 'eth0')",
        rusqlite::params![machine, NOW - 5],
    )
    .unwrap();
    let names = HashMap::new();
    // Its addresses not known (an older Ghostship): every alert, as before.
    let door = open_door(&db, &machine, 443, &names, NOW).unwrap().unwrap();
    assert_eq!(door.times, 2 + 5 + 7);
    db.execute(
        "UPDATE machines SET own_addresses = '192.168.1.10\nfd00::10' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    let door = open_door(&db, &machine, 443, &names, NOW).unwrap().unwrap();
    assert_eq!(door.times, 2);
    assert_eq!(door.devices, 1);
    assert_eq!(door.top[0].ip, "203.0.113.9");
}
