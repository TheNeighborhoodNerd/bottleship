use super::*;
use ghostship_proto::{GhostshipIntro, pair_start};

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    // Most tests here use intrusion alerts, which start switched off (#301).
    crate::features::Features::ALL.write(&connection).unwrap();
    connection
}

fn intro(keys: &Keypair) -> GhostshipIntro {
    GhostshipIntro {
        public_key: keys.public.to_vec(),
        hostname: "pi-hole".into(),
        version: "0.1.0".into(),
    }
}

#[test]
fn a_code_pairs_once_within_its_time() {
    let mut db = db();
    let (id, code) = add(&db, "Media server", 1000).unwrap().unwrap();
    assert!(!get(&db, &id).unwrap().unwrap().paired);
    let (machine, psk) = waiting_code(&db, &code.id(), 1001).unwrap().unwrap();
    assert_eq!(machine, id);
    assert_eq!(psk, code.psk().unwrap());
    // Too late.
    assert!(
        waiting_code(&db, &code.id(), 1000 + CODE_MINUTES * 60)
            .unwrap()
            .is_none()
    );

    let ghost = Keypair::generate().unwrap();
    let (_, first) = pair_start(&code, &intro(&ghost)).unwrap();
    let hello = ghostship_proto::pair_hello(&first).unwrap();
    let answer = BottleshipIntro {
        public_key: vec![1; 32],
        machine: id.clone(),
    };
    let (heard, _) = ghostship_proto::pair_answer(&psk, &hello, &answer).unwrap();
    // It was the watcher before (a re-pairing): no longer (#125).
    db.execute("UPDATE machines SET watcher = 1 WHERE id = ?1", [&id])
        .unwrap();
    assert!(paired(&mut db, &code.id(), &id, &heard, 1002, None).unwrap());
    // The same code again (a second Ghostship racing the first): refused.
    assert!(!paired(&mut db, &code.id(), &id, &heard, 1002, None).unwrap());
    // Another machine can't take the same key.
    let (other, other_code) = add(&db, "Other", 1003).unwrap().unwrap();
    assert!(!paired(&mut db, &other_code.id(), &other, &heard, 1004, None).unwrap());
    let machine = get(&db, &id).unwrap().unwrap();
    assert!(machine.paired);
    assert_eq!(machine.hostname, "pi-hole");
    assert!(!machine.watcher, "a new pairing is never the watcher");
    assert_eq!(key_of(&db, &id).unwrap(), Some(ghost.public));
    // Used up.
    assert!(waiting_code(&db, &code.id(), 1003).unwrap().is_none());
}

#[test]
fn one_address_cant_use_a_code_up_for_everyone() {
    let mut tries = WrongFrom::default();
    let start = Instant::now();
    for _ in 0..CODE_TRIES_PER_ADDRESS {
        assert!(address_may_try(&mut tries, "AB12", "203.0.113.9", start));
        note_wrong_from(&mut tries, "AB12", "203.0.113.9", start);
    }
    assert!(!address_may_try(&mut tries, "AB12", "203.0.113.9", start));
    // Another address, or another code, may still try.
    assert!(address_may_try(&mut tries, "AB12", "198.51.100.4", start));
    assert!(address_may_try(&mut tries, "CD34", "203.0.113.9", start));
    // Once the code's time is up, the tries are forgotten.
    let later = start + Duration::from_secs(u64::try_from(CODE_MINUTES * 60).unwrap() + 1);
    assert!(address_may_try(&mut tries, "AB12", "203.0.113.9", later));
    assert!(tries.is_empty());
}

#[test]
fn wrong_tries_use_a_code_up_and_a_new_code_replaces_the_old() {
    let db = db();
    let (id, code) = add(&db, "Pi", 1000).unwrap().unwrap();
    for _ in 0..CODE_TRIES {
        assert!(waiting_code(&db, &code.id(), 1001).unwrap().is_some());
        wrong_try(&db, &code.id()).unwrap();
    }
    assert!(waiting_code(&db, &code.id(), 1001).unwrap().is_none());
    let again = new_pairing_code(&db, &id, 1002).unwrap().unwrap();
    assert!(waiting_code(&db, &again.id(), 1003).unwrap().is_some());
    assert_eq!(
        new_pairing_code(&db, "no-such-machine", 1003).unwrap(),
        None
    );
}

#[test]
fn names_and_the_machine_limit_are_checked() {
    let db = db();
    assert_eq!(
        add(&db, "  ", 1).unwrap().unwrap_err(),
        AddRefused::NameMissing
    );
    assert_eq!(
        add(&db, &"x".repeat(61), 1).unwrap().unwrap_err(),
        AddRefused::NameTooLong
    );
    for n in 0..MAX_MACHINES {
        add(&db, &format!("m{n}"), 1).unwrap().unwrap();
    }
    assert_eq!(
        add(&db, "one more", 1).unwrap().unwrap_err(),
        AddRefused::TooMany
    );
}

fn stats(cpu: f32, used: u64, disk_used: u64, celsius: f32) -> Stats {
    Stats {
        at: 0,
        cpu_percent: cpu,
        cores: 4,
        memory_used: used,
        memory_total: 1000,
        load: [0.5, 0.0, 0.0],
        // Not said: readings a while apart would otherwise be restarts.
        uptime_seconds: 0,
        disks: vec![Disk {
            name: "system".into(),
            used: disk_used,
            total: 100,
        }],
        temperatures: vec![Temperature {
            name: "cpu".into(),
            celsius,
        }],
        gpus: Vec::new(),
        drives: Vec::new(),
        addresses: Vec::new(),
        ..Stats::default()
    }
}

/// A machine with a key (as if paired), and that key.
fn paired_machine(db: &Connection, name: &str) -> (String, [u8; KEY_LEN]) {
    let (id, _) = add(db, name, 0).unwrap().unwrap();
    let key = Keypair::generate().unwrap().public;
    db.execute(
        "UPDATE machines SET ghostship_key = ?2 WHERE id = ?1",
        (&id, key.as_slice()),
    )
    .unwrap();
    (id, key)
}

/// #187: once a day is summed, a later tidy that has already deleted the
/// start of that day doesn't sum what is left over it.
#[test]
fn a_days_summary_is_not_rewritten_from_part_of_the_day() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let day = 86_400;
    record_stats(&db, &id, &key, &stats(30.0, 200, 50, 40.0), day + 100).unwrap();
    record_stats(&db, &id, &key, &stats(10.0, 200, 50, 40.0), day + 50_000).unwrap();
    tidy(&db, 2 * day + 10).unwrap();
    assert!((days(&db, &id).unwrap()[0].cpu_max - 30.0).abs() < 0.01);
    // A week on, the morning reading is gone but the evening one is kept.
    tidy(&db, day + READINGS_DAYS * day + 1000).unwrap();
    assert_eq!(readings(&db, &id, 0).unwrap().len(), 1);
    let summary = days(&db, &id).unwrap();
    assert_eq!(summary.len(), 1);
    assert!(
        (summary[0].cpu_max - 30.0).abs() < 0.01,
        "rewritten from part of the day"
    );
}

#[test]
fn readings_are_kept_a_week_and_summarised_for_ninety_days() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let day = 86_400;
    record_stats(&db, &id, &key, &stats(10.0, 200, 50, 40.0), day).unwrap();
    // Too soon after the last one (a Ghostship reconnecting to send more):
    // dropped, whatever the connection.
    record_stats(&db, &id, &key, &stats(99.0, 999, 99, 99.0), day + 5).unwrap();
    record_stats(&db, &id, &key, &stats(30.0, 400, 90, 70.0), day + 60).unwrap();
    // Bad numbers are tamed, not stored.
    record_stats(
        &db,
        &id,
        &key,
        &stats(f32::NAN, 5000, 500, f32::INFINITY),
        day + 120,
    )
    .unwrap();
    assert_eq!(latest(&db, &id).unwrap().unwrap().at, day + 120);
    let today = readings(&db, &id, 0).unwrap();
    assert_eq!(today.len(), 3);
    assert_eq!(today[2].cpu, 0.0);
    assert_eq!(today[2].memory_used, 1000, "used never more than total");
    assert!(today[2].temperatures.is_empty());

    tidy(&db, 2 * day + 10).unwrap();
    let summary = days(&db, &id).unwrap();
    assert_eq!(summary.len(), 1);
    assert_eq!(summary[0].day, day);
    assert!((summary[0].cpu_max - 30.0).abs() < 0.01);
    assert!((summary[0].disk_max - 1.0).abs() < 0.01);
    assert_eq!(summary[0].temp_max, Some(70.0));
    // Still there within the week; gone after it, the summary kept.
    assert_eq!(readings(&db, &id, 0).unwrap().len(), 3);
    tidy(&db, day + READINGS_DAYS * day + 200).unwrap();
    assert!(readings(&db, &id, 0).unwrap().is_empty());
    assert_eq!(days(&db, &id).unwrap().len(), 1);
    tidy(&db, day + SUMMARY_DAYS * day + 200).unwrap();
    assert!(days(&db, &id).unwrap().is_empty());

    // Removing a machine removes everything about it.
    record_stats(&db, &id, &key, &stats(1.0, 1, 1, 1.0), 5).unwrap();
    assert_eq!(remove(&db, &id).unwrap().as_deref(), Some("Box"));
    assert!(readings(&db, &id, 0).unwrap().is_empty());
    assert_eq!(remove(&db, &id).unwrap(), None);
}

/// #186: sector counts come from the machine; ones so big their sum would
/// wrap still raise the alert, never hide it.
#[test]
fn huge_sector_counts_still_raise_the_drive_alert() {
    let drive = ghostship_proto::Drive {
        device: "/dev/sda".into(),
        pending: Some(u64::MAX),
        uncorrectable: Some(1),
        ..Default::default()
    };
    let found = drive_trouble(&drive);
    assert!(found.is_some(), "the alert was hidden");
}

#[test]
fn drive_health_is_kept_and_a_failing_drive_raises_an_alert() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let healthy = ghostship_proto::Drive {
        device: "/dev/sda".into(),
        model: "WDC Red".into(),
        passed: Some(true),
        temperature: Some(34.0),
        power_on_hours: Some(35_120),
        reallocated: Some(3),
        pending: Some(0),
        uncorrectable: Some(0),
        ..Default::default()
    };
    let mut first = stats(10.0, 200, 50, 40.0);
    first.drives = vec![healthy.clone()];
    record_stats(&db, &id, &key, &first, 1000).unwrap();
    // A few moved sectors alone are only shown, never alerted.
    assert!(
        conditions::list(&db, &id)
            .unwrap()
            .iter()
            .all(|condition| condition.kind != "drive")
    );
    assert_eq!(
        readings(&db, &id, 0).unwrap()[0].drives[0].reallocated,
        Some(3)
    );
    // Sectors it can't read: a warning.
    let mut second = stats(10.0, 200, 50, 40.0);
    second.drives = vec![ghostship_proto::Drive {
        pending: Some(8),
        ..healthy.clone()
    }];
    record_stats(&db, &id, &key, &second, 1060).unwrap();
    let raised = conditions::list(&db, &id).unwrap();
    let drive = raised
        .iter()
        .find(|condition| condition.kind == "drive")
        .unwrap();
    assert_eq!(drive.subject, "/dev/sda");
    assert_eq!(drive.level, conditions::Level::Warning);
    assert!(
        drive.detail.contains("8 sectors it can't read"),
        "{}",
        drive.detail
    );
    // SMART says failing: critical.
    let mut third = stats(10.0, 200, 50, 40.0);
    third.drives = vec![ghostship_proto::Drive {
        passed: Some(false),
        ..healthy.clone()
    }];
    record_stats(&db, &id, &key, &third, 1120).unwrap();
    let raised = conditions::list(&db, &id).unwrap();
    let drive = raised
        .iter()
        .find(|condition| condition.kind == "drive")
        .unwrap();
    assert_eq!(drive.level, conditions::Level::Critical);
    // Names are cleaned and odd numbers tamed when kept.
    let mut wild = stats(10.0, 200, 50, 40.0);
    wild.drives = vec![ghostship_proto::Drive {
        device: "/dev/sd\u{0}b".into(),
        temperature: Some(f32::NAN),
        available_spare: Some(250),
        ..Default::default()
    }];
    wild.drives.extend((0..80).map(|n| ghostship_proto::Drive {
        device: format!("/dev/x{n}"),
        ..Default::default()
    }));
    record_stats(&db, &id, &key, &wild, 1180).unwrap();
    let kept = readings(&db, &id, 1180).unwrap();
    assert_eq!(kept[0].drives.len(), MAX_DRIVES);
    assert!(!kept[0].drives[0].device.contains('\u{0}'));
    assert_eq!(kept[0].drives[0].temperature, None);
    assert_eq!(kept[0].drives[0].available_spare, Some(100));
}

#[test]
fn graphics_cards_are_kept_tamed_and_summarised_by_the_hottest() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let day = 86_400;
    let card = |name: &str, temperature: f32| ghostship_proto::Gpu {
        name: name.into(),
        temperature: Some(temperature),
        busy_percent: Some(40.0),
        memory_used: Some(100),
        memory_total: Some(1000),
        power_watts: Some(12.5),
    };
    let mut first = stats(10.0, 200, 50, 40.0);
    first.gpus = vec![card("Quadro", 43.0), card("Other", 71.0)];
    record_stats(&db, &id, &key, &first, day).unwrap();
    let mut wild = stats(10.0, 200, 50, 40.0);
    wild.gpus = vec![ghostship_proto::Gpu {
        name: "Bad\u{0}Card".into(),
        temperature: Some(f32::NAN),
        busy_percent: Some(900.0),
        memory_used: Some(5000),
        memory_total: Some(1000),
        power_watts: Some(-3.0),
    }];
    wild.gpus
        .extend((0..40).map(|n| card(&format!("g{n}"), 1.0)));
    record_stats(&db, &id, &key, &wild, day + 60).unwrap();
    let kept = readings(&db, &id, 0).unwrap();
    assert_eq!(kept[0].gpus.len(), 2);
    assert_eq!(kept[0].gpus[0].name, "Quadro");
    assert_eq!(kept[0].gpus[0].memory_total, Some(1000));
    assert_eq!(kept[1].gpus.len(), 16);
    let bad = &kept[1].gpus[0];
    assert!(!bad.name.contains('\u{0}'));
    assert_eq!(bad.temperature, None);
    assert_eq!(bad.busy_percent, Some(100.0));
    assert_eq!(bad.memory_used, Some(1000), "used never more than total");
    assert_eq!(bad.power_watts, Some(0.0));
    tidy(&db, 2 * day + 10).unwrap();
    assert_eq!(days(&db, &id).unwrap()[0].gpu_temp_max, Some(71.0));
}

#[test]
fn swap_network_and_disk_speed_are_kept_tamed() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let mut first = stats(10.0, 200, 50, 40.0);
    first.swap_used = 5;
    first.swap_total = 10;
    first.network = vec![ghostship_proto::NetworkRate {
        name: "eth0".into(),
        receive: 1000,
        send: 20,
        signal: None,
    }];
    first.disk_io = vec![ghostship_proto::DiskRate {
        name: "sda".into(),
        read: 7,
        write: 9,
        busy: None,
        wait: None,
    }];
    first.container_usage = vec![ghostship_proto::ContainerUsage {
        name: "jelly\u{0}fin".into(),
        cpu_percent: f32::NAN,
        memory_used: 5,
        memory_limit: 9,
        receive: 3,
        send: 4,
        network_missing: false,
        disk_read: None,
        disk_write: None,
    }];
    record_stats(&db, &id, &key, &first, 1000).unwrap();
    let mut wild = stats(10.0, 200, 50, 40.0);
    wild.swap_used = 99;
    wild.swap_total = 10;
    wild.network = (0..40)
        .map(|n| ghostship_proto::NetworkRate {
            name: format!("if\u{0}{n}"),
            receive: 1,
            send: 1,
            signal: None,
        })
        .collect();
    record_stats(&db, &id, &key, &wild, 1100).unwrap();
    let kept = readings(&db, &id, 0).unwrap();
    assert_eq!((kept[0].swap_used, kept[0].swap_total), (5, 10));
    assert_eq!(kept[0].network[0].receive, 1000);
    assert_eq!(kept[0].disk_io[0].write, 9);
    assert_eq!(kept[0].container_usage[0].name, "jellyfin");
    assert_eq!(
        kept[0].container_usage[0].cpu_percent, 0.0,
        "NaN is not stored"
    );
    assert_eq!(kept[0].container_usage[0].send, 4);
    assert_eq!(kept[1].swap_used, 10, "used never more than the total");
    assert_eq!(kept[1].network.len(), ghostship_proto::MAX_RATES);
    assert!(!kept[1].network[0].name.contains('\u{0}'));
    // A reading from before these existed has none.
    assert!(kept[1].disk_io.is_empty());
}

#[test]
fn load_averages_file_cache_and_disk_time_are_kept_tamed() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let disk = |busy, wait| ghostship_proto::DiskRate {
        name: "sda".into(),
        read: 1,
        write: 1,
        busy,
        wait,
    };
    let mut first = stats(10.0, 200, 50, 40.0);
    first.load = [0.5, 2.5, 3.5];
    first.memory_cache = Some(300);
    first.disk_io = vec![disk(Some(250.0), Some(12.5))];
    record_stats(&db, &id, &key, &first, 1000).unwrap();
    // Not numbers, below nothing, and more cache than there is memory.
    let mut wild = stats(10.0, 200, 50, 40.0);
    wild.load = [0.5, f32::NAN, -1.0];
    wild.memory_cache = Some(5000);
    wild.disk_io = vec![disk(Some(f32::NAN), None)];
    record_stats(&db, &id, &key, &wild, 1100).unwrap();
    // An older Ghostship sends none of the new figures.
    let older = stats(10.0, 200, 50, 40.0);
    record_stats(&db, &id, &key, &older, 1200).unwrap();
    let kept = readings(&db, &id, 0).unwrap();
    assert_eq!((kept[0].load5, kept[0].load15), (Some(2.5), Some(3.5)));
    assert_eq!(kept[0].memory_cache, Some(300));
    assert_eq!(kept[0].disk_io[0].busy, Some(100.0), "busy is a share");
    assert_eq!(kept[0].disk_io[0].wait, Some(12.5));
    assert_eq!((kept[1].load5, kept[1].load15), (None, Some(0.0)));
    assert_eq!(kept[1].memory_cache, Some(1000), "never more than memory");
    assert_eq!(kept[1].disk_io[0].busy, None);
    assert_eq!(kept[2].memory_cache, None);
    assert_eq!(kept[2].disk_io, Vec::new());
}

#[test]
fn a_thinned_stretch_averages_or_tops_the_new_figures_and_leaves_old_ones_out() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    for (at, five, cache, busy) in [
        (1000, 1.0, 100, 10.0),
        (1100, 2.0, 200, 20.0),
        (1200, 6.0, 600, 90.0),
    ] {
        let mut now = stats(10.0, 200, 50, 40.0);
        now.load = [0.5, five, 0.0];
        now.memory_cache = Some(cache);
        now.disk_io = vec![ghostship_proto::DiskRate {
            name: "sda".into(),
            read: 1,
            write: 1,
            busy: Some(busy),
            wait: Some(busy / 2.0),
        }];
        record_stats(&db, &id, &key, &now, at).unwrap();
    }
    // A stretch an older Ghostship made: no cache, no disk time.
    for at in [8000, 8100] {
        record_stats(&db, &id, &key, &stats(10.0, 200, 50, 40.0), at).unwrap();
    }
    let hour = 3600;
    let average = readings_picked(&db, &id, 0, i64::MAX, hour, Pick::Average).unwrap();
    let first = &average[0];
    assert_eq!(first.load5, Some(3.0));
    assert_eq!(first.memory_cache, Some(300));
    assert_eq!(first.disk_io[0].busy, Some(40.0));
    assert_eq!(first.disk_io[0].wait, Some(20.0));
    let highest = readings_picked(&db, &id, 0, i64::MAX, hour, Pick::Highest).unwrap();
    assert_eq!(highest[0].load5, Some(6.0));
    assert_eq!(highest[0].memory_cache, Some(600));
    assert_eq!(highest[0].disk_io[0].busy, Some(90.0));
    // The old stretch has load (always sent) but no cache and no disk time.
    let old = average.last().unwrap();
    assert!(old.at >= 8000);
    assert_eq!(old.memory_cache, None);
    assert!(old.disk_io.is_empty());
}

#[test]
fn containers_and_hello_are_cleaned() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let hello_message = FromGhostship::Hello {
        version: "0.1".into(),
        hostname: "pi-hole\u{7}".into(),
        os: "Linux".into(),
        arch: "aarch64".into(),
        allowed: vec!["stats".into(), "contain,ers".into()],
        features: Vec::new(),
        seat: None,
        details: None,
    };
    assert!(hello(&db, &id, &key, &hello_message, 9).unwrap());
    // The wrong key: nothing is kept.
    assert!(!hello(&db, &id, &[7; KEY_LEN], &hello_message, 9).unwrap());
    let many: Vec<Container> = (0..300)
        .map(|n| Container {
            oom_killed: false,
            pod: (n == 0).then(|| "web\u{7}log".to_string()),
            protected: false,
            labels: Vec::new(),
            name: format!("c{n}"),
            image: "img".into(),
            state: "running".into(),
            status: "Up".into(),
            health: None,
            ports: vec![],
        })
        .collect();
    record_containers(&db, &id, &key, &many, 10).unwrap();
    let machine = get(&db, &id).unwrap().unwrap();
    assert_eq!(machine.hostname, "pi-hole");
    assert_eq!(
        machine.allowed,
        vec!["stats", "containers"],
        "no commas inside a word"
    );
    assert_eq!(machine.containers.len(), 200);
    assert_eq!(machine.last_seen, Some(10));
    // The pod a Ghostship names is kept, cleaned; without one there is none.
    assert_eq!(machine.containers[0].pod.as_deref(), Some("weblog"));
    assert_eq!(machine.containers[1].pod, None);
}

#[test]
fn a_refusal_in_apparmors_words_flags_the_host_once_until_its_next_hello() {
    let db = db();
    let (id, _) = paired_machine(&db, "nas");
    assert!(!get(&db, &id).unwrap().unwrap().bus_blocked());
    note_bus_blocked(&db, &id).unwrap();
    note_bus_blocked(&db, &id).unwrap();
    let machine = get(&db, &id).unwrap().unwrap();
    assert!(machine.bus_blocked());
    let flag = ghostship_proto::FEATURE_BUS_BLOCKED;
    assert_eq!(
        machine.features.iter().filter(|one| *one == flag).count(),
        1
    );
}

#[test]
fn update_outcomes_are_taken_only_when_asked_for() {
    assert!(!take_update("m-take", "app"), "never asked");
    expect_update("m-take", "app");
    assert!(take_update("m-take", "app"));
    assert!(!take_update("m-take", "app"), "each outcome once");
    // A second click refused while the first runs leaves the first's.
    expect_update("m-take", "app");
    expect_update("m-take", "app");
    forget_update("m-take", "app");
    assert!(take_update("m-take", "app"));
    assert!(!take_update("m-take", "app"));
    expect_update("m-take", "bad name!");
    assert!(!take_update("m-take", "bad name!"));
    for n in 0..10 {
        expect_update("m-limit", &format!("app{n}"));
    }
    let taken = (0..10)
        .filter(|n| take_update("m-limit", &format!("app{n}")))
        .count();
    assert_eq!(taken, UPDATES_PER_MINUTE, "a few a minute per machine");
}

#[test]
fn a_finished_update_stops_saying_a_newer_image_waits() {
    let db = db();
    let (machine, key) = paired_machine(&db, "Pi");
    for name in ["done", "failed", "remade"] {
        db.execute(
            "INSERT INTO container_updates
             (machine_id, container, image, state, source, can_update, why_not, quadlet, volumes, checked_at)
             VALUES (?1, ?2, 'x', 'newer', 'registry', 1, NULL, 0, '[]', 50)",
            (&machine, name),
        )
        .unwrap();
    }
    for (name, outcome) in [
        ("done", ghostship_proto::UpdateOutcome::Updated),
        ("failed", ghostship_proto::UpdateOutcome::PutBack),
    ] {
        record_update(&db, &machine, &key, &came(name, outcome, None), false, 100).unwrap();
    }
    // Made again, but not brought up to date: the newer image still waits.
    let outcome = ghostship_proto::UpdateOutcome::Updated;
    record_update(
        &db,
        &machine,
        &key,
        &came("remade", outcome, None),
        true,
        100,
    )
    .unwrap();
    let still: Vec<String> = db
        .prepare("SELECT container FROM container_updates WHERE state = 'newer' ORDER BY container")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(still, ["failed", "remade"]);
}

/// An update's result as a Ghostship says it.
fn came(
    container: &str,
    outcome: ghostship_proto::UpdateOutcome,
    request: Option<u64>,
) -> ghostship_proto::AwayUpdate {
    ghostship_proto::AwayUpdate {
        container: container.to_string(),
        outcome,
        message: "said".to_string(),
        request,
    }
}

#[test]
fn a_result_sent_again_is_written_down_once() {
    use ghostship_proto::UpdateOutcome::PutBack;
    let db = db();
    let (machine, key) = paired_machine(&db, "Pi");
    let update = came("web", PutBack, Some(41));
    for _ in 0..2 {
        assert!(record_update(&db, &machine, &key, &update, false, 100).unwrap());
    }
    let summary = ghostship_proto::AwaySummary {
        id: 1,
        seconds: 30,
        items: Vec::new(),
        updates: vec![update],
    };
    assert!(record_away(&db, &machine, &key, &summary, 200).unwrap());
    let alerts: i64 = db
        .query_row("SELECT COUNT(*) FROM event_outbox", [], |row| row.get(0))
        .unwrap();
    assert_eq!(alerts, 1);
}

#[test]
fn a_machines_update_alerts_stop_at_its_share_of_the_hour() {
    let db = db();
    let (machine, key) = paired_machine(&db, "Pi");
    for n in 0..15 {
        assert!(
            record_update(
                &db,
                &machine,
                &key,
                &came(
                    &format!("app{n}"),
                    ghostship_proto::UpdateOutcome::PutBack,
                    None
                ),
                false,
                100,
            )
            .unwrap()
        );
    }
    let told: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM event_outbox WHERE kind = 'update_put_back'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(told, 10, "the machine's share, not one per update");
}

#[test]
fn a_processor_held_busy_for_ten_minutes_alerts_once_and_a_spike_does_not() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let events = |db: &Connection| -> i64 {
        db.query_row(
            "SELECT COUNT(*) FROM event_outbox WHERE subject LIKE '%processor%'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    // A spike: busy for two minutes only.
    for step in 0..12 {
        record_stats(
            &db,
            &id,
            &key,
            &stats(99.0, 200, 50, 40.0),
            1000 + step * 10,
        )
        .unwrap();
    }
    assert_eq!(events(&db), 0, "two minutes is not a problem");
    // Held busy for eleven minutes: told once, however many readings follow.
    for step in 0..70 {
        record_stats(
            &db,
            &id,
            &key,
            &stats(95.0, 200, 50, 40.0),
            2000 + step * 10,
        )
        .unwrap();
    }
    assert_eq!(events(&db), 1);
    let listed = conditions::list(&db, &id).unwrap();
    assert!(
        listed.iter().any(|c| c.kind == "busy"
            && c.subject == "cpu"
            && c.level == conditions::Level::Warning),
        "{listed:?}"
    );
    // Memory at 20 % is not a condition.
    assert!(!listed.iter().any(|c| c.subject == "memory"));
}

#[test]
fn conditions_alert_once_per_change() {
    use conditions::{CLEAR_SECONDS, Found, Kind, Level};
    let db = db();
    let (machine, _) = add(&db, "Media server", 1).unwrap().unwrap();
    let events = |db: &Connection| -> Vec<(String, String)> {
        let mut statement = db
            .prepare("SELECT kind, subject FROM event_outbox ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let disks = vec!["system".to_string()];
    let full = |level| Found {
        subject: "system".into(),
        level,
        detail: "Disk system is 90 % full".into(),
    };
    let apply = |db: &Connection, found: &[Found], reported: &[String], at: i64| {
        conditions::apply(
            db,
            &machine,
            "Media server",
            Kind::Disk,
            found,
            Some(reported),
            at,
        )
        .unwrap();
    };
    apply(&db, &[full(Level::Warning)], &disks, 10);
    apply(&db, &[full(Level::Warning)], &disks, 20);
    assert_eq!(events(&db).len(), 1, "raised once, not per reading");
    assert!(
        events(&db)[0]
            .1
            .contains("Media server: Disk system is 90 % full (warning)")
    );
    apply(&db, &[full(Level::Critical)], &disks, 30);
    assert_eq!(events(&db).len(), 2, "worse: told again");
    apply(&db, &[full(Level::Warning)], &disks, 40);
    assert_eq!(events(&db).len(), 2, "better but not cleared: quiet");
    assert_eq!(
        conditions::list(&db, &machine).unwrap()[0].first_seen,
        10,
        "since when it started"
    );
    // Gone, but not for long enough: still there.
    apply(&db, &[], &disks, 50);
    assert_eq!(conditions::list(&db, &machine).unwrap().len(), 1);
    apply(&db, &[], &disks, 40 + CLEAR_SECONDS + 1);
    let all = events(&db);
    assert_eq!(all.len(), 3);
    assert_eq!(all[2].0, "machine_cleared");
    assert!(all[2].1.contains("below 83 %"));
    // A disk that stops being reported is dropped quietly, not "fixed".
    apply(&db, &[full(Level::Critical)], &disks, 1000);
    apply(&db, &[], &[], 1010);
    assert!(conditions::list(&db, &machine).unwrap().is_empty());
    assert!(
        !events(&db).last().unwrap().1.contains("below"),
        "no all-clear for a vanished disk"
    );
    // Duplicate subjects in one report: one row, the worse level.
    apply(
        &db,
        &[full(Level::Warning), full(Level::Critical)],
        &disks,
        2000,
    );
    let shown = conditions::list(&db, &machine).unwrap();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].level, Level::Critical);
}

/// A disk's new name (its line in Ghostship's file gives it): nothing stays
/// open under the old one, and the new one raises its own alert.
#[test]
fn a_full_disk_under_a_new_name_is_alerted_and_the_old_one_goes() {
    let db = db();
    let (machine, _) = add(&db, "Box", 1).unwrap().unwrap();
    let full = |name: &str| Disk {
        name: name.to_string(),
        used: 95,
        total: 100,
    };
    let check = |disks: &[Disk], now: i64| {
        let latest = Latest {
            disks,
            drives: &[],
            drives_read: None,
            running_down: &[],
            pools: &[],
            checks: &[],
        };
        check_readings(&db, &machine, &latest, now).unwrap();
    };
    let warnings = || {
        db.query_row(
            "SELECT COUNT(*) FROM event_outbox WHERE kind = 'machine_warning'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
    };
    check(&[full("/mnt/films")], 10);
    assert_eq!(warnings(), 1);
    check(&[full("films")], 20);
    let open = conditions::list(&db, &machine).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].subject, "films");
    assert_eq!(warnings(), 2);
    check(&[full("films")], 30);
    assert_eq!(warnings(), 2, "told once");
}

/// What quiet hours can let through: a host offline, a drive failing.
#[test]
fn only_an_offline_host_and_a_failing_drive_are_urgent() {
    use conditions::{Found, Kind, Level};
    let db = db();
    let (machine, _) = add(&db, "Box", 1).unwrap().unwrap();
    for (n, (kind, level, urgent)) in [
        (Kind::Offline, Level::Warning, true),
        (Kind::Drive, Level::Critical, true),
        (Kind::Drive, Level::Warning, false),
        (Kind::Disk, Level::Critical, false),
    ]
    .into_iter()
    .enumerate()
    {
        let found = Found {
            subject: format!("it-{n}"),
            level,
            detail: "x".into(),
        };
        db.execute("DELETE FROM event_outbox", []).unwrap();
        conditions::apply(&db, &machine, "Box", kind, &[found], None, 100 + n as i64).unwrap();
        let said: bool = db
            .query_row(
                "SELECT urgent FROM event_outbox WHERE kind = 'machine_warning'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(said, urgent, "{kind:?} {level:?}");
    }
}

/// A flood that quiet hours hold back must not use up the urgent one's place,
/// and "back" is urgent only when "offline" was told in the same quiet hours.
#[test]
fn an_offline_host_is_told_after_a_flood_and_so_is_its_return() {
    use conditions::{Found, Kind, Level};
    let db = db();
    let (machine, _) = add(&db, "Night", 1).unwrap().unwrap();
    let quiet = crate::alerts::quiet::Quiet {
        on: true,
        ..Default::default()
    };
    assert!(crate::alerts::quiet::set(&db, &quiet).unwrap());
    let last = |db: &Connection| -> (String, bool) {
        db.query_row(
            "SELECT kind, urgent FROM event_outbox ORDER BY id DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    };
    // Two in the morning of the second day, in the default 23:00 to 07:00.
    let night = 26 * 60 * 60;
    let flood: Vec<Found> = (0..40)
        .map(|n| Found {
            subject: format!("c{n}"),
            level: Level::Warning,
            detail: "x".into(),
        })
        .collect();
    let offline = || Found {
        subject: "host".into(),
        level: Level::Warning,
        detail: "x".into(),
    };
    let look = |kind: Kind, found: &[Found], at: i64| {
        conditions::apply(&db, &machine, "Night", kind, found, None, at).unwrap();
    };
    look(Kind::Container, &flood, night);
    assert_eq!(last(&db), ("machine_warning".to_owned(), false));
    look(Kind::Offline, &[offline()], night + 60);
    assert_eq!(last(&db), ("machine_warning".to_owned(), true));
    look(Kind::Offline, &[], night + 600);
    assert_eq!(last(&db), ("machine_cleared".to_owned(), true));
    // Offline since before quiet hours: nobody was woken, so its return waits.
    db.execute("DELETE FROM event_outbox", []).unwrap();
    look(Kind::Offline, &[offline()], night + 20 * 60 * 60);
    look(Kind::Offline, &[], night + 24 * 60 * 60);
    assert_eq!(last(&db), ("machine_cleared".to_owned(), false));
}

#[test]
fn a_flood_of_problems_is_limited_per_machine() {
    use conditions::{Found, Kind, Level};
    let db = db();
    let (machine, _) = add(&db, "Flood", 1).unwrap().unwrap();
    let count = |db: &Connection| -> i64 {
        db.query_row("SELECT COUNT(*) FROM event_outbox", [], |row| row.get(0))
            .unwrap()
    };
    for round in 0..5 {
        let found: Vec<Found> = (0..40)
            .map(|n| Found {
                subject: format!("c{round}-{n}"),
                level: Level::Warning,
                detail: "x".into(),
            })
            .collect();
        let names: Vec<String> = found.iter().map(|f| f.subject.clone()).collect();
        conditions::apply(
            &db,
            &machine,
            "Flood",
            Kind::Container,
            &found,
            Some(&names),
            100 + round,
        )
        .unwrap();
    }
    assert_eq!(count(&db), 11, "ten alerts and one summary in the hour");
    assert!(
        conditions::list(&db, &machine).unwrap().len() <= 50 * 5,
        "kept on the page"
    );
}

#[test]
fn quiet_machines_are_offline_and_back() {
    let db = db();
    let (machine, _) = add(&db, "Pi", 1).unwrap().unwrap();
    // Just paired, never heard from yet: not offline.
    db.execute(
        "UPDATE machines SET ghostship_key = zeroblob(32), paired_at = 100 WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    check_offline(&db, 150).unwrap();
    assert!(
        conditions::list(&db, &machine).unwrap().is_empty(),
        "paired lately"
    );
    db.execute(
        "UPDATE machines SET last_seen = 100 WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    check_offline(&db, 150).unwrap();
    assert!(
        conditions::list(&db, &machine).unwrap().is_empty(),
        "heard from lately"
    );
    let quiet_at = 100 + conditions::OFFLINE_SECONDS + 1;
    check_offline(&db, quiet_at).unwrap();
    assert_eq!(conditions::list(&db, &machine).unwrap()[0].kind, "offline");
    db.execute(
        "UPDATE machines SET last_seen = ?2 WHERE id = ?1",
        (&machine, quiet_at + 10),
    )
    .unwrap();
    check_offline(&db, quiet_at + 20).unwrap();
    assert_eq!(
        conditions::list(&db, &machine).unwrap().len(),
        1,
        "back, but only just"
    );
    db.execute(
        "UPDATE machines SET last_seen = ?2 WHERE id = ?1",
        (&machine, quiet_at + conditions::CLEAR_SECONDS + 5),
    )
    .unwrap();
    check_offline(&db, quiet_at + conditions::CLEAR_SECONDS + 10).unwrap();
    assert!(conditions::list(&db, &machine).unwrap().is_empty());
}

#[test]
fn a_summary_from_while_away_is_one_entry_and_one_alert() {
    use ghostship_proto::{
        AwayItem, AwayKind, AwaySummary, AwayUpdate, UpdateOutcome, conditions::Level,
    };
    let db = db();
    let (machine, _) = add(&db, "Media server", 1).unwrap().unwrap();
    db.execute(
        "UPDATE machines SET ghostship_key = zeroblob(32) WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    let key = [0u8; KEY_LEN];
    let item = |subject: &str| AwayItem {
        subject: subject.into(),
        kind: AwayKind::Disk { percent: 96.4 },
        worst: Level::Critical,
        first_ago: 300,
        last_ago: 10,
        times: 2,
        still: true,
    };
    let mut items: Vec<AwayItem> = (0..80).map(|n| item(&format!("d{n}"))).collect();
    // A made-up kind of text can't get in: Bottleship writes the words.
    items.push(AwayItem {
        subject: "bad name!".into(),
        kind: AwayKind::Container {
            trouble: ghostship_proto::conditions::Trouble::Restarting,
        },
        ..item("x")
    });
    expect_update(&machine, "sonarr");
    let summary = AwaySummary {
        id: 7,
        seconds: 3 * 3600 + 300,
        items,
        updates: vec![
            AwayUpdate {
                container: "sonarr".into(),
                outcome: UpdateOutcome::PutBack,
                message: "sonarr's update was put back: it stopped".into(),
                request: None,
            },
            AwayUpdate {
                container: "radarr".into(),
                outcome: UpdateOutcome::Broken,
                message: "radarr: never asked".into(),
                request: None,
            },
        ],
    };
    assert!(record_away(&db, &machine, &key, &summary, 68_400).unwrap());
    let events: Vec<(String, String)> = {
        let mut statement = db
            .prepare("SELECT kind, subject FROM event_outbox ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(events.len(), 1, "one alert for the whole summary");
    assert_eq!(events[0].0, "machine_warning");
    assert!(events[0].1.starts_with("While Media server couldn't reach Bottleship (3 hours 5 minutes, until 19:00 UTC): Disk d0 reached 96 % full (critical), 2 times, still so"), "{}", events[0].1);
    // The wrong key: nothing.
    assert!(!record_away(&db, &machine, &[1u8; KEY_LEN], &summary, 70_001).unwrap());
}

#[test]
fn summaries_are_stored_once_and_not_too_often() {
    let machine = "gate-test";
    assert!(matches!(away_gate(machine, 1), AwayGate::Store));
    assert!(
        matches!(away_gate(machine, 1), AwayGate::TooSoon),
        "the same one while it is being stored"
    );
    away_stored(machine, 1);
    assert!(
        matches!(away_gate(machine, 1), AwayGate::AlreadyStored),
        "the same one again: only confirmed"
    );
    assert!(
        matches!(away_gate(machine, 2), AwayGate::Store),
        "what settled just after is shown too"
    );
    assert!(matches!(away_gate(machine, 3), AwayGate::Store));
    assert!(
        matches!(away_gate(machine, 4), AwayGate::TooSoon),
        "only so many in ten minutes"
    );
}

#[test]
fn the_watchdog_warns_online_about_what_skips_the_gate() {
    let db = db();
    let (machine, _) = add(&db, "Media server", 1).unwrap().unwrap();
    db.execute(
        "UPDATE machines SET ghostship_key = zeroblob(32), hostname = 'box' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    let key = [0u8; KEY_LEN];
    db.execute(
        "INSERT INTO apps (name, address, upstream, visibility, created_at) VALUES ('Sonarr', 'sonarr.example.test', 'localhost:8989', 'signed_in', 1)",
        [],
    )
    .unwrap();
    let c = |name: &str, image: &str, port: &str| Container {
        oom_killed: false,
        pod: None,
        protected: false,
        labels: Vec::new(),
        name: name.into(),
        image: image.into(),
        state: "running".into(),
        status: "Up".into(),
        health: None,
        ports: vec![port.into()],
    };
    let wide = [
        c("bottleship", "bottleship:1", "0.0.0.0:8585->8585/tcp"),
        c("ghostship", "ghostship:1", "0.0.0.0:9000->9000/tcp"),
        c(
            "sonarr",
            "lscr.io/linuxserver/sonarr",
            "0.0.0.0:8989->8989/tcp",
        ),
    ];
    let watchdog = |db: &Connection| -> Vec<String> {
        conditions::list(db, &machine)
            .unwrap()
            .into_iter()
            .map(|condition| condition.subject)
            .filter(|subject| subject.starts_with(conditions::WATCHDOG))
            .collect()
    };
    assert!(record_containers(&db, &machine, &key, &wide, 100).unwrap());
    assert!(watchdog(&db).is_empty(), "at home, the gate isn't in play");
    db.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('exposure', 'online')",
        [],
    )
    .unwrap();
    record_containers(&db, &machine, &key, &wide, 200).unwrap();
    let mut found = watchdog(&db);
    found.sort();
    assert_eq!(
        found,
        ["watchdog: ghostship", "watchdog: sonarr.example.test"]
    );
    // Fixed (published on 127.0.0.1 only): told as fixed after five minutes.
    let narrow = [
        c("bottleship", "bottleship:1", "127.0.0.1:8585->8585/tcp"),
        c("ghostship", "ghostship:1", "9000/tcp"),
        c(
            "sonarr",
            "lscr.io/linuxserver/sonarr",
            "127.0.0.1:8989->8989/tcp",
        ),
    ];
    record_containers(&db, &machine, &key, &narrow, 300).unwrap();
    assert_eq!(watchdog(&db).len(), 2, "not yet: five minutes fine first");
    record_containers(
        &db,
        &machine,
        &key,
        &narrow,
        200 + conditions::CLEAR_SECONDS + 1,
    )
    .unwrap();
    assert!(watchdog(&db).is_empty());
    let cleared: i64 = db
        .query_row("SELECT count(*) FROM event_outbox WHERE kind = 'machine_cleared' AND subject LIKE '%around the gate%'", [], |row| row.get(0))
        .unwrap();
    assert_eq!(cleared, 2, "each told as fixed");
}

#[test]
fn one_machine_watches_and_gets_only_the_ticked_alerts() {
    let db = db();
    let sealer = crate::auth::GitSealer::for_tests();
    let (first, _) = add(&db, "Media server", 1000).unwrap().unwrap();
    let (second, _) = add(&db, "Backups", 1000).unwrap().unwrap();
    db.execute("UPDATE machines SET allowed = 'stats,watch'", [])
        .unwrap();
    // Ticked: an ntfy topic and an email (email can't go from the watcher).
    for (address, kinds) in [
        (
            "ntfys://ntfy.sh/ship-alerts",
            vec![crate::events::EventKind::BottleshipDown],
        ),
        (
            "mailto:owner@example.com",
            vec![crate::events::EventKind::BottleshipDown],
        ),
        (
            "ntfys://ntfy.sh/other",
            vec![crate::events::EventKind::AppDown],
        ),
    ] {
        let destination = crate::alerts::Destination::parse(address).unwrap();
        let id = crate::alerts::add(&db, &destination, &kinds, 1000).unwrap();
        let sealed = sealer.seal(id, crate::alerts::SEALED, address).unwrap();
        crate::alerts::set_sealed(&db, id, &sealed).unwrap();
    }
    assert!(
        watch_request(&db, &sealer, &first, 1)
            .unwrap()
            .to
            .is_empty()
    );
    assert!(
        !watch_known(&db, &first).unwrap(),
        "never watched: sent nothing"
    );
    assert_eq!(set_watcher(&db, &first, true).unwrap(), vec![first.clone()]);
    assert_eq!(watcher(&db).unwrap(), Some(first.clone()));
    let request = watch_request(&db, &sealer, &first, 1).unwrap();
    assert_eq!(
        request.to,
        vec![ghostship_proto::WatchTo::Ntfy {
            base: "https://ntfy.sh".into(),
            topic: "ship-alerts".into(),
            token: None
        }],
        "only the ticked ntfy topic"
    );
    assert!(request.down.message.contains("Media server"));
    // Choosing another stops the first; both are told, and the first is
    // told again on every connection.
    assert_eq!(
        set_watcher(&db, &second, true).unwrap(),
        vec![first.clone(), second.clone()]
    );
    assert!(!get(&db, &first).unwrap().unwrap().watcher);
    assert!(
        watch_known(&db, &first).unwrap(),
        "it may still hold a copy"
    );
    assert!(
        watch_request(&db, &sealer, &first, 1)
            .unwrap()
            .to
            .is_empty()
    );
    // A machine that no longer allows it gets nothing.
    db.execute(
        "UPDATE machines SET allowed = 'stats' WHERE id = ?1",
        [&second],
    )
    .unwrap();
    assert!(
        watch_request(&db, &sealer, &second, 1)
            .unwrap()
            .to
            .is_empty()
    );
    assert_eq!(
        set_watcher(&db, &second, false).unwrap(),
        vec![second.clone()]
    );
    assert_eq!(watcher(&db).unwrap(), None);
}

#[test]
fn a_machines_devices_are_kept_only_when_it_allows_them() {
    let mut db = db();
    let (machine, key) = paired_machine(&db, "Pi");
    let seen = vec![
        ghostship_proto::Neighbour {
            mac: "AA:BB:CC:00:11:22".into(),
            ip: "192.168.1.20".into(),
            ..Default::default()
        },
        ghostship_proto::Neighbour {
            mac: "not a mac".into(),
            ip: "192.168.1.21".into(),
            ..Default::default()
        },
        ghostship_proto::Neighbour {
            mac: "02:00:00:00:00:09".into(),
            ip: "127.0.0.1".into(),
            ..Default::default()
        },
    ];
    let count = |db: &Connection| -> i64 {
        db.query_row("SELECT COUNT(*) FROM network_devices", [], |row| row.get(0))
            .unwrap()
    };
    // Not allowed: nothing kept.
    assert!(record_devices(&mut db, &machine, &key, &seen, 10).unwrap());
    assert_eq!(count(&db), 0);
    db.execute(
        "UPDATE machines SET allowed = 'stats,devices' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    // Another key: refused.
    assert!(!record_devices(&mut db, &machine, &[7u8; KEY_LEN], &seen, 20).unwrap());
    assert_eq!(count(&db), 0);
    assert!(record_devices(&mut db, &machine, &key, &seen, 30).unwrap());
    let listed = crate::network::list(&db, None).unwrap();
    assert_eq!(listed.len(), 2);
    let first = listed
        .iter()
        .find(|device| device.mac == "aa:bb:cc:00:11:22")
        .unwrap();
    assert_eq!(first.ips, vec!["192.168.1.20"]);
    assert_eq!(first.sources, vec!["Pi"]);
    // A loopback address isn't kept, but the device is.
    let other = listed
        .iter()
        .find(|device| device.mac == "02:00:00:00:00:09")
        .unwrap();
    assert!(other.ips.is_empty());
    // The machine shows as a source; removing it removes what it saw.
    assert_eq!(crate::network::sources(&db).unwrap()[0].name, "Pi");
    db.execute("DELETE FROM machines WHERE id = ?1", [&machine])
        .unwrap();
    let seen_rows: i64 = db
        .query_row("SELECT COUNT(*) FROM network_seen", [], |row| row.get(0))
        .unwrap();
    assert_eq!(seen_rows, 0);
}

#[test]
fn only_a_hello_listing_names_is_sent_names_wanted() {
    let hello = |features: &[&str]| FromGhostship::Hello {
        version: "1".into(),
        hostname: "h".into(),
        os: "L".into(),
        arch: "x".into(),
        allowed: vec!["devices".into(), "sweep".into()],
        features: features.iter().map(|word| (*word).to_string()).collect(),
        seat: None,
        details: None,
    };
    assert!(names_understood(&hello(&["inventory", "names"])));
    assert!(!names_understood(&hello(&[])));
    assert!(!names_understood(&hello(&["inventory", "hostwatch"])));
    assert!(!names_understood(&FromGhostship::Forgotten));
}

#[test]
fn kinds_from_a_sweep_are_checked_and_kept() {
    let mut db = db();
    let (machine, key) = paired_machine(&db, "Pi");
    let printer = "3c:22:fb:00:00:09";
    let seen = vec![ghostship_proto::Neighbour {
        mac: printer.into(),
        ip: "192.168.1.30".into(),
        kinds: vec!["printer".into(), "<b>".into(), "ssh".into()],
        ..Default::default()
    }];
    let get = |db: &Connection| {
        crate::network::list(db, Some(printer))
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
    };
    // Without `sweep`, kinds are ignored.
    db.execute(
        "UPDATE machines SET allowed = 'devices' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    assert!(record_devices(&mut db, &machine, &key, &seen, 10).unwrap());
    assert!(get(&db).announced.is_empty());
    // With it, only known words, in their order.
    db.execute(
        "UPDATE machines SET allowed = 'devices,sweep' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    assert!(record_devices(&mut db, &machine, &key, &seen, 20).unwrap());
    assert_eq!(get(&db).announced, vec!["printer", "ssh"]);
    // A stored word that isn't known (an older or edited row) is dropped.
    db.execute(
        "UPDATE network_seen SET announced = 'printer,<i>' WHERE mac = ?1",
        [printer],
    )
    .unwrap();
    assert_eq!(get(&db).announced, vec!["printer"]);
}

#[test]
fn names_from_a_sweep_are_checked_and_ranked() {
    use crate::network::NameSource;
    let mut db = db();
    let (machine, key) = paired_machine(&db, "Pi");
    let neighbour =
        |mac: &str, ip: &str, ptr: Option<&str>, mdns: Option<&str>| ghostship_proto::Neighbour {
            mac: mac.into(),
            ip: ip.into(),
            ptr: ptr.map(str::to_string),
            mdns: mdns.map(str::to_string),
            kinds: Vec::new(),
        };
    let pi = "b8:27:eb:00:00:01";
    let phone = "da:a1:19:00:00:02";
    let seen = vec![
        neighbour(
            pi,
            "192.168.1.20",
            Some("pi.home"),
            Some("raspberrypi.local"),
        ),
        neighbour(phone, "192.168.1.21", Some("phone.home"), Some("<b>x</b>")),
        neighbour(
            "3c:22:fb:00:00:03",
            "192.168.1.22",
            Some("nas_box.home"),
            None,
        ),
    ];
    let get = |db: &Connection, mac: &str| {
        crate::network::list(db, Some(mac))
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
    };
    // Without `sweep`, names are ignored.
    db.execute(
        "UPDATE machines SET allowed = 'devices' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    assert!(record_devices(&mut db, &machine, &key, &seen, 10).unwrap());
    assert_eq!(get(&db, pi).reported, None);
    db.execute(
        "UPDATE machines SET allowed = 'devices,sweep' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    assert!(record_devices(&mut db, &machine, &key, &seen, 20).unwrap());
    // Multicast DNS beats a reverse name.
    let found = get(&db, pi);
    assert_eq!(found.reported.as_deref(), Some("raspberrypi.local"));
    assert_eq!(found.reported_by, Some(NameSource::Mdns("Pi".into())));
    // A name that isn't plain is dropped, and the next one used.
    let found = get(&db, phone);
    assert_eq!(found.reported.as_deref(), Some("phone.home"));
    assert_eq!(found.reported_by, Some(NameSource::Ptr("Pi".into())));
    assert_eq!(get(&db, "3c:22:fb:00:00:03").reported, None);
    // Makers: the IEEE list, never for a private address.
    assert_eq!(found.maker, None);
    assert!(found.private_address());
    let found = get(&db, pi);
    assert_eq!(found.maker.as_deref(), Some("Raspberry Pi Foundation"));
    assert_eq!(found.maker_by, None);
    // Pi-hole's own record beats both, even when older; and its maker wins.
    db.execute(
        "INSERT INTO app_connections (name, kind, address, created_at) VALUES ('Pi-hole', 'pihole', 'http://192.168.104.2', 1)",
        [],
    )
    .unwrap();
    let connection = db.last_insert_rowid();
    let pihole = crate::integrations::devices::Device {
        mac: pi.into(),
        name: Some("kitchen-pi".into()),
        ips: Vec::new(),
        kind: None,
        uplink: None,
        signal: None,
        maker: Some("Raspberry Pi Ltd".into()),
        name_from: None,
        seen_ago: Some(0),
        announced: Vec::new(),
        now: Default::default(),
    };
    crate::network::record(&mut db, &format!("connection:{connection}"), &[pihole], 5).unwrap();
    let found = get(&db, pi);
    assert_eq!(found.reported.as_deref(), Some("kitchen-pi"));
    assert_eq!(
        found.reported_by,
        Some(NameSource::Source("Pi-hole".into()))
    );
    assert_eq!(found.maker.as_deref(), Some("Raspberry Pi Ltd"));
    assert_eq!(found.maker_by.as_deref(), Some("Pi-hole"));
    // The admin's name beats everything.
    assert!(crate::network::save(&db, pi, "Den Pi", "", false).unwrap());
    assert_eq!(get(&db, pi).shown_name(), Some("Den Pi"));
}

#[test]
fn suricata_alerts_are_kept_only_where_allowed() {
    use ghostship_proto::{
        AwayItem, AwayKind, AwaySummary, SecurityEvent, SecurityKind, SecurityRepeat,
        SecurityReport, SuricataHealth, conditions::Level,
    };
    let db = db();
    let (machine, _) = add(&db, "Media server", 1).unwrap().unwrap();
    db.execute(
        "UPDATE machines SET ghostship_key = zeroblob(32), allowed = 'stats' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    let key = [0u8; KEY_LEN];
    let event = SecurityEvent {
        kind: SecurityKind::Alert,
        at: 50,
        signature_id: 2_100_498,
        signature: "<b>ET</b>\u{7} test".into(),
        category: "Attempted Information Leak".into(),
        severity: 1,
        proto: "TCP".into(),
        src_ip: "203.0.113.5".into(),
        src_port: Some(51234),
        dest_ip: "not an address".into(),
        dest_port: Some(443),
        in_iface: "eth0".into(),
    };
    let report = SecurityReport {
        events: vec![event],
        repeats: Vec::new(),
        more: 3,
        refused: 2,
        health: Some(SuricataHealth {
            packets: 1000,
            kernel_drops: 20,
            rules_loaded: Some(40_000),
            ..SuricataHealth::default()
        }),
    };
    let count = |db: &Connection, table: &str| -> i64 {
        db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
    };
    // Not allowed by the machine: nothing kept.
    assert!(record_security(&db, &machine, &key, &report, 100).unwrap());
    assert_eq!(count(&db, "security_alerts"), 0);
    // The wrong key: refused.
    assert!(!record_security(&db, &machine, &[1u8; KEY_LEN], &report, 100).unwrap());
    db.execute(
        "UPDATE machines SET allowed = 'stats,suricata' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    assert!(record_security(&db, &machine, &key, &report, 100).unwrap());
    let (signature, src, dest, times): (String, Option<String>, Option<String>, i64) = db
        .query_row(
            "SELECT signature, src_ip, dest_ip, times FROM security_alerts",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        signature, "<b>ET</b> test",
        "plain text, escaped when shown"
    );
    assert_eq!(src.as_deref(), Some("203.0.113.5"));
    assert_eq!(dest, None);
    assert_eq!(times, 1);
    // A repeat count adds to that row.
    let repeat = SecurityReport {
        repeats: vec![SecurityRepeat {
            kind: SecurityKind::Alert,
            signature_id: 2_100_498,
            signature: "ET test".into(),
            severity: 1,
            src_ip: "203.0.113.5".into(),
            times: 41,
        }],
        ..SecurityReport::default()
    };
    assert!(record_security(&db, &machine, &key, &repeat, 3700).unwrap());
    let (times, last): (i64, i64) = db
        .query_row("SELECT times, last_at FROM security_alerts", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!((times, last), (42, 3700));
    let (packets, drops, more, refused): (i64, i64, i64, i64) = db
        .query_row(
            "SELECT packets, kernel_drops, more, refused FROM suricata_health",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!((packets, drops, more, refused), (1000, 20, 3, 2));
    // From the summary of time away: a row, and words in the activity log.
    let summary = AwaySummary {
        id: 9,
        seconds: 600,
        items: vec![
            AwayItem {
                subject: "ET SCAN secret-rule-name".into(),
                kind: AwayKind::Intrusion {
                    kind: SecurityKind::Alert,
                    signature_id: 7,
                    severity: 1,
                },
                worst: Level::Critical,
                first_ago: 500,
                last_ago: 20,
                times: 5,
                still: false,
            },
            AwayItem {
                subject: "decoder.ipv4.trunc_pkt".into(),
                kind: AwayKind::Intrusion {
                    kind: SecurityKind::Anomaly,
                    signature_id: 0,
                    severity: 0,
                },
                worst: Level::Warning,
                first_ago: 500,
                last_ago: 20,
                times: 2,
                still: false,
            },
            AwayItem {
                subject: "Suricata".into(),
                kind: AwayKind::SuricataStopped,
                worst: Level::Warning,
                first_ago: 400,
                last_ago: 0,
                times: 1,
                still: true,
            },
        ],
        updates: Vec::new(),
    };
    assert!(record_away(&db, &machine, &key, &summary, 5000).unwrap());
    assert_eq!(count(&db, "security_alerts"), 3);
    let anomalies: i64 = db
        .query_row(
            "SELECT count(*) FROM security_alerts WHERE kind = 'anomaly' AND while_away = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(anomalies, 1, "the real kind is kept");
    let said: String = db
        .query_row(
            "SELECT after FROM activity ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(said.contains("7 Suricata alerts, see Settings"), "{said}");
    // No rule's name in the activity log, nor in any event (tokens with
    // hear_events and webhooks get an event's subject as it is).
    let subjects: Vec<String> = {
        let mut statement = db.prepare("SELECT subject FROM event_outbox").unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert!(!subjects.is_empty(), "a critical alert while away is told");
    for text in subjects.iter().chain([&said]) {
        assert!(!text.contains("secret-rule-name"), "{text}");
        assert!(!text.contains("trunc_pkt"), "{text}");
    }
    // Kept 30 days, then counts: by the hourly tidy, for every machine.
    tidy(&db, 5000 + SECURITY_KEEP_SECONDS).unwrap();
    assert_eq!(count(&db, "security_alerts"), 0);
    // One count each: the alert, and the two learned while away (an alert
    // and an anomaly, which are counted by their own name).
    assert_eq!(count(&db, "security_alert_counts"), 3);
}

/// Step 50b's "done when": an alert at or above the floor is sent, and a
/// repeat of it within the hour is counted, not sent again.
#[test]
fn a_suricata_alert_is_sent_once_and_its_repeat_is_counted() {
    use ghostship_proto::{SecurityEvent, SecurityKind, SecurityReport};
    let db = db();
    let (machine, _) = add(&db, "Media server", 1).unwrap().unwrap();
    db.execute(
        "UPDATE machines SET ghostship_key = zeroblob(32), allowed = 'stats,suricata'
          WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    let key = [0u8; KEY_LEN];
    let event = |severity: u8| SecurityEvent {
        kind: SecurityKind::Alert,
        at: 50,
        signature_id: 9_000_001,
        signature: "Bottleship test".into(),
        category: String::new(),
        severity,
        proto: "TCP".into(),
        src_ip: "192.168.1.30".into(),
        src_port: Some(51234),
        dest_ip: "192.168.1.10".into(),
        dest_port: Some(80),
        in_iface: "eth0".into(),
    };
    let report = |severity| SecurityReport {
        events: vec![event(severity)],
        ..SecurityReport::default()
    };
    let sent = |db: &Connection| -> i64 {
        db.query_row(
            "SELECT count(*) FROM event_outbox WHERE kind = 'intrusion_alert'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert!(record_security(&db, &machine, &key, &report(1), 100).unwrap());
    assert_eq!(sent(&db), 1);
    // Ghostship (restarted) sends it again within the hour.
    assert!(record_security(&db, &machine, &key, &report(1), 700).unwrap());
    assert_eq!(sent(&db), 1, "counted, not sent again");
    let times: i64 = db
        .query_row("SELECT sum(times) FROM security_alerts", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(times, 2);
    // Below the floor (high only by default): listed, not sent.
    let mut low = report(3);
    low.events[0].signature_id = 9_000_002;
    assert!(record_security(&db, &machine, &key, &low, 800).unwrap());
    assert_eq!(sent(&db), 1);
}

#[test]
fn anomaly_repeats_add_to_their_own_row() {
    use ghostship_proto::{SecurityEvent, SecurityKind, SecurityRepeat, SecurityReport};
    let db = db();
    let (machine, _) = add(&db, "Media server", 1).unwrap().unwrap();
    db.execute(
        "UPDATE machines SET ghostship_key = zeroblob(32), allowed = 'suricata' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    let key = [0u8; KEY_LEN];
    let anomaly = |name: &str, at: i64| SecurityEvent {
        kind: SecurityKind::Anomaly,
        at,
        signature_id: 0,
        signature: name.into(),
        category: "decode".into(),
        severity: 0,
        proto: "UDP".into(),
        src_ip: "192.168.104.9".into(),
        src_port: None,
        dest_ip: "192.168.104.1".into(),
        dest_port: None,
        in_iface: "eth0".into(),
    };
    let first = SecurityReport {
        // A time far in the past and one far ahead are pulled in.
        events: vec![anomaly("decoder.a", 0), anomaly("decoder.b", i64::MAX)],
        ..SecurityReport::default()
    };
    let now = 100 * 24 * 60 * 60;
    assert!(record_security(&db, &machine, &key, &first, now).unwrap());
    let repeat = SecurityReport {
        repeats: vec![SecurityRepeat {
            kind: SecurityKind::Anomaly,
            signature_id: 0,
            signature: "decoder.a".into(),
            severity: 0,
            src_ip: "192.168.104.9".into(),
            times: 4,
        }],
        ..SecurityReport::default()
    };
    assert!(record_security(&db, &machine, &key, &repeat, now + 10).unwrap());
    let rows: Vec<(String, i64, i64)> = {
        let mut statement = db
            .prepare("SELECT signature, times, event_at FROM security_alerts ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(rows[0].0, "decoder.a");
    assert_eq!(rows[0].1, 5, "its own row");
    assert_eq!(rows[1].1, 1, "not the newer anomaly's");
    assert_eq!(rows[0].2, now - EVENT_AT_PAST);
    assert_eq!(rows[1].2, now + EVENT_AT_AHEAD);
}

#[test]
fn a_machine_can_send_only_a_few_reports_a_minute() {
    let machine = "security-rate-test";
    for _ in 0..SECURITY_REPORTS_A_MINUTE {
        assert!(take_security(machine));
    }
    assert!(!take_security(machine), "past the limit");
    assert!(take_security("another-machine"), "per machine");
}

/// Review of 50b: a report with the last hour's repeats and this hour's
/// first alert of the same rule keeps both, and sends the new one.
#[test]
fn old_repeats_and_a_new_hours_first_alert_in_one_report_both_count() {
    use ghostship_proto::{SecurityEvent, SecurityKind, SecurityRepeat, SecurityReport};
    let db = db();
    let (machine, _) = add(&db, "Media server", 1).unwrap().unwrap();
    db.execute(
        "UPDATE machines SET ghostship_key = zeroblob(32), allowed = 'suricata' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    let key = [0u8; KEY_LEN];
    let event = SecurityEvent {
        kind: SecurityKind::Alert,
        at: 50,
        signature_id: 9_000_001,
        signature: "Bottleship test".into(),
        category: String::new(),
        severity: 1,
        proto: "TCP".into(),
        src_ip: "192.168.1.30".into(),
        src_port: None,
        dest_ip: "192.168.1.10".into(),
        dest_port: None,
        in_iface: "eth0".into(),
    };
    let first = SecurityReport {
        events: vec![event.clone()],
        ..SecurityReport::default()
    };
    assert!(record_security(&db, &machine, &key, &first, 100).unwrap());
    // Just under an hour later by Bottleship's clock, Ghostship's hour is
    // over: its count, and the next hour's first alert.
    let next = SecurityReport {
        events: vec![event],
        repeats: vec![SecurityRepeat {
            kind: SecurityKind::Alert,
            signature_id: 9_000_001,
            signature: "Bottleship test".into(),
            severity: 1,
            src_ip: "192.168.1.30".into(),
            times: 41,
        }],
        ..SecurityReport::default()
    };
    assert!(record_security(&db, &machine, &key, &next, 100 + 3590).unwrap());
    let rows: Vec<i64> = db
        .prepare("SELECT times FROM security_alerts ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(rows, [42, 1]);
    let sent: i64 = db
        .query_row(
            "SELECT count(*) FROM event_outbox WHERE kind = 'intrusion_alert'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(sent, 2, "the new hour's first alert is sent");
}

#[test]
fn an_inventory_is_kept_only_while_containers_are_allowed() {
    let db = db();
    let (id, key) = paired_machine(&db, "Inventory");
    let answer = inventory::Inventory {
        at: 5,
        containers: vec![ghostship_proto::inventory::ContainerDetail {
            name: "jellyfin".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    // Not allowed: nothing kept.
    assert!(inventory::store(&db, &id, &key, answer.clone()).unwrap());
    assert!(inventory::get(&db, &id).unwrap().is_none());
    record_allowed(&db, &id, &key, &["containers".into()], None, 1).unwrap();
    assert!(inventory::store(&db, &id, &key, answer.clone()).unwrap());
    assert_eq!(
        inventory::get(&db, &id).unwrap().unwrap().containers[0].name,
        "jellyfin"
    );
    // Another key (paired again): refused, and the connection should end.
    assert!(!inventory::store(&db, &id, &[9u8; KEY_LEN], answer).unwrap());
    // No longer allowed: forgotten.
    record_allowed(&db, &id, &key, &["stats".into()], None, 2).unwrap();
    assert!(inventory::get(&db, &id).unwrap().is_none());
}

#[test]
fn an_inventory_goes_with_its_machine() {
    let db = db();
    let (id, key) = paired_machine(&db, "Gone");
    record_allowed(&db, &id, &key, &["containers".into()], None, 1).unwrap();
    inventory::store(&db, &id, &key, inventory::Inventory::default()).unwrap();
    assert!(inventory::get(&db, &id).unwrap().is_some());
    remove(&db, &id).unwrap();
    assert!(inventory::get(&db, &id).unwrap().is_none());
}

#[test]
fn a_hello_without_containers_forgets_the_inventory() {
    let db = db();
    let (id, key) = paired_machine(&db, "Came back");
    record_allowed(&db, &id, &key, &["containers".into()], None, 1).unwrap();
    inventory::store(&db, &id, &key, inventory::Inventory::default()).unwrap();
    let said = |allowed: &[&str]| FromGhostship::Hello {
        version: "1".into(),
        hostname: "box".into(),
        os: "L".into(),
        arch: "x".into(),
        allowed: allowed.iter().map(|w| (*w).to_string()).collect(),
        features: Vec::new(),
        seat: None,
        details: None,
    };
    // Another key's Hello changes nothing.
    hello(&db, &id, &[9u8; KEY_LEN], &said(&["stats"]), 2).unwrap();
    record_allowed(&db, &id, &[9u8; KEY_LEN], &["stats".into()], None, 2).unwrap();
    assert!(inventory::get(&db, &id).unwrap().is_some());
    // Its own Hello, with containers no longer allowed: forgotten.
    hello(&db, &id, &key, &said(&["stats"]), 3).unwrap();
    assert!(inventory::get(&db, &id).unwrap().is_none());
}

#[test]
fn switching_containers_off_forgets_the_short_list_too() {
    let db = db();
    let (id, key) = paired_machine(&db, "Switched off");
    let fill = || {
        record_allowed(&db, &id, &key, &["containers".into()], None, 1).unwrap();
        db.execute(
            "UPDATE machines SET containers = ?1, containers_at = 1",
            [r#"[{"name":"jellyfin","image":"j","state":"running","status":"Up","ports":[]}]"#],
        )
        .unwrap();
        assert_eq!(get(&db, &id).unwrap().unwrap().containers.len(), 1);
    };
    let gone = || {
        let machine = get(&db, &id).unwrap().unwrap();
        assert!(machine.containers.is_empty());
        assert_eq!(machine.containers_at, None);
    };
    // Said while connected, and said in the hello after being away.
    fill();
    record_allowed(&db, &id, &key, &["stats".into()], None, 2).unwrap();
    gone();
    fill();
    let said = FromGhostship::Hello {
        version: "1".into(),
        hostname: "box".into(),
        os: "L".into(),
        arch: "x".into(),
        allowed: vec!["stats".into()],
        features: Vec::new(),
        seat: None,
        details: None,
    };
    hello(&db, &id, &key, &said, 3).unwrap();
    gone();
}

#[test]
fn only_a_ghostship_that_knows_them_is_told_to_send_suricata_alerts() {
    let hello = |features: Vec<String>| FromGhostship::Hello {
        version: "0.1.0".into(),
        hostname: "pi".into(),
        os: "Linux".into(),
        arch: "aarch64".into(),
        allowed: vec!["stats".into(), "suricata".into()],
        features,
        seat: None,
        details: None,
    };
    // An older Ghostship (no features, or not this one): nothing it
    // doesn't know.
    assert_eq!(security_wanted(&hello(Vec::new()), 5), None);
    assert_eq!(security_wanted(&hello(vec!["inventory".into()]), 5), None);
    assert_eq!(
        security_wanted(
            &hello(vec![
                "inventory".into(),
                ghostship_proto::FEATURE_SECURITY.into()
            ]),
            5
        ),
        Some(ToGhostship::SecurityWanted(Ping { at: 5 }))
    );
    // Not a Hello: never.
    assert_eq!(security_wanted(&FromGhostship::Forgotten, 5), None);
}

mod host_watch {
    use super::*;
    use ghostship_proto::hostwatch::{HostWatchReport, Listening, Risk, SshFailures, WatchedFile};

    /// Accounts 1 and 2, for who marked something expected.
    fn accounts(db: &Connection) {
        for (id, name) in [(1, "sam"), (2, "lee")] {
            db.execute(
                "INSERT OR IGNORE INTO accounts (id, username, username_key, password_hash, role, created_at)
                 VALUES (?1, ?2, ?2, 'x', 'admin', 0)",
                (id, name),
            )
            .unwrap();
        }
    }

    fn watched(db: &Connection) -> (String, [u8; KEY_LEN]) {
        accounts(db);
        let (id, key) = paired_machine(db, "Watched");
        record_allowed(
            db,
            &id,
            &key,
            &["containers".into(), "hostwatch".into()],
            None,
            1,
        )
        .unwrap();
        (id, key)
    }

    fn port(n: u16) -> Listening {
        Listening {
            protocol: "tcp".into(),
            address: "0.0.0.0".into(),
            port: n,
        }
    }

    fn risk(name: &str, image: &str) -> Risk {
        Risk {
            name: name.into(),
            image: image.into(),
            ..Risk::default()
        }
    }

    fn report(ports: &[u16], containers: Vec<Risk>, files: &[(&str, &str)]) -> HostWatchReport {
        HostWatchReport {
            listening: Some(ports.iter().map(|n| port(*n)).collect()),
            containers: Some(containers),
            files: Some(
                files
                    .iter()
                    .map(|(path, hmac)| WatchedFile {
                        path: (*path).into(),
                        hmac: (*hmac).into(),
                    })
                    .collect(),
            ),
            ..HostWatchReport::default()
        }
    }

    fn host(db: &Connection, id: &str) -> Vec<(String, String)> {
        conditions::list(db, id)
            .unwrap()
            .into_iter()
            .filter(|c| c.kind == "host")
            .map(|c| (c.subject, conditions::level_key(c.level).to_string()))
            .collect()
    }

    fn alerts(db: &Connection) -> i64 {
        db.query_row("SELECT COUNT(*) FROM event_outbox", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn the_baseline_warns_about_nothing_new_and_a_new_port_comes_and_goes() {
        let db = db();
        let (id, key) = watched(&db);
        let base = report(
            &[22, 80],
            vec![risk("sonarr", "lscr.io/linuxserver/sonarr:4")],
            &[("quadlets/0/a.container", "aa")],
        );
        assert!(hostwatch::record(&db, &id, &key, &base, 100).unwrap());
        assert!(host(&db, &id).is_empty());
        let before = alerts(&db);
        // A new port, and an update of sonarr (a new tag of a known image).
        let later = report(
            &[22, 80, 2222],
            vec![risk("sonarr", "lscr.io/linuxserver/sonarr:5")],
            &[("quadlets/0/a.container", "aa")],
        );
        hostwatch::record(&db, &id, &key, &later, 200).unwrap();
        assert_eq!(
            host(&db, &id),
            vec![("port tcp 0.0.0.0:2222".into(), "warning".into())]
        );
        assert_eq!(alerts(&db), before + 1);
        // Closed, and gone long enough: told as fixed.
        hostwatch::record(&db, &id, &key, &base, 200 + conditions::CLEAR_SECONDS + 1).unwrap();
        assert!(host(&db, &id).is_empty());
        assert_eq!(alerts(&db), before + 2);
    }

    #[test]
    fn a_port_a_container_publishes_is_the_watchdogs_not_news() {
        let db = db();
        let (id, key) = watched(&db);
        let containers = vec![Container {
            oom_killed: false,
            pod: None,
            protected: false,
            labels: Vec::new(),
            name: "jellyfin".into(),
            image: "j".into(),
            state: "running".into(),
            status: "Up".into(),
            health: None,
            ports: vec!["0.0.0.0:8096->8096/tcp".into()],
        }];
        record_containers(&db, &id, &key, &containers, 50).unwrap();
        hostwatch::record(&db, &id, &key, &report(&[22], Vec::new(), &[]), 100).unwrap();
        hostwatch::record(&db, &id, &key, &report(&[22, 8096], Vec::new(), &[]), 200).unwrap();
        assert!(host(&db, &id).is_empty());
    }

    #[test]
    fn new_containers_and_images_warn_but_updates_dont() {
        let db = db();
        let (id, key) = watched(&db);
        hostwatch::record(
            &db,
            &id,
            &key,
            &report(&[], vec![risk("sonarr", "sonarr:4")], &[]),
            100,
        )
        .unwrap();
        let later = vec![
            risk("sonarr", "sonarr:5"),
            risk("sonarr-ghostship-old", "sonarr:4"),
            risk("miner", "evil/miner:latest"),
        ];
        hostwatch::record(&db, &id, &key, &report(&[], later, &[]), 200).unwrap();
        assert_eq!(
            host(&db, &id),
            vec![
                ("container miner".into(), "warning".into()),
                ("image evil/miner".into(), "warning".into()),
            ]
        );
    }

    #[test]
    fn the_socket_and_privileged_mode_are_critical_from_the_start_and_only_the_admin_may_accept_them()
     {
        let db = db();
        let (id, key) = watched(&db);
        let mut portainer = risk("portainer", "portainer/portainer-ce");
        portainer.socket = true;
        let mut caddy = risk("caddy", "caddy");
        caddy.host_network = true;
        hostwatch::record(
            &db,
            &id,
            &key,
            &report(&[], vec![portainer.clone(), caddy.clone()], &[]),
            100,
        )
        .unwrap();
        assert_eq!(
            host(&db, &id),
            vec![
                ("socket portainer".into(), "critical".into()),
                ("host network caddy".into(), "warning".into()),
            ]
        );
        // A Co-Admin can't accept the socket; can accept the host network.
        // (Inside a transaction, as the page calls it.)
        let mut db = db;
        {
            let t = db.transaction().unwrap();
            assert_eq!(
                hostwatch::mark_expected(&t, &id, "socket portainer", 2, false, 150).unwrap(),
                Err(hostwatch::NotExpected::AdminOnly)
            );
            assert!(
                hostwatch::mark_expected(&t, &id, "host network caddy", 2, false, 150)
                    .unwrap()
                    .is_ok()
            );
            assert!(
                hostwatch::mark_expected(&t, &id, "socket portainer", 1, true, 150)
                    .unwrap()
                    .is_ok()
            );
            t.commit().unwrap();
        }
        let before = alerts(&db);
        assert!(host(&db, &id).is_empty());
        // Accepted: not warned about again, and no "fixed" alert was sent.
        hostwatch::record(
            &db,
            &id,
            &key,
            &report(&[], vec![portainer.clone(), caddy.clone()], &[]),
            200,
        )
        .unwrap();
        assert!(host(&db, &id).is_empty());
        assert_eq!(alerts(&db), before);
        // Another image under the accepted name: critical again.
        let mut swapped = portainer;
        swapped.image = "evil/portainer".into();
        hostwatch::record(&db, &id, &key, &report(&[], vec![swapped, caddy], &[]), 300).unwrap();
        assert!(host(&db, &id).contains(&("socket portainer".into(), "critical".into())));
    }

    #[test]
    fn rights_as_strong_as_privileged_mode_are_critical_and_devices_a_warning() {
        let db = db();
        let (id, key) = watched(&db);
        let mut tool = risk("tool", "tool:1");
        tool.strong_caps = vec!["SYS_ADMIN".into(), "MADE_UP".into()];
        tool.pid_host = true;
        tool.host_roots = vec!["/var".into()];
        let mut jellyfin = risk("jellyfin", "jellyfin:10");
        jellyfin.devices = vec!["/dev/dri/renderD128".into()];
        let mut disk = risk("disk", "disk:1");
        disk.devices = vec!["/dev/sda".into()];
        hostwatch::record(
            &db,
            &id,
            &key,
            &report(&[], vec![tool.clone(), jellyfin, disk], &[]),
            100,
        )
        .unwrap();
        let found = host(&db, &id);
        for critical in [
            "strong rights tool",
            "host processes tool",
            "host folders tool",
        ] {
            assert!(
                found.contains(&(critical.into(), "critical".into())),
                "{critical}: {found:?}"
            );
        }
        assert!(found.contains(&("devices jellyfin".into(), "warning".into())));
        assert!(found.contains(&("devices disk".into(), "critical".into())));
        let detail: Vec<String> = conditions::list(&db, &id)
            .unwrap()
            .into_iter()
            .map(|c| c.detail)
            .collect();
        assert!(
            detail
                .iter()
                .any(|d| d.contains("SYS_ADMIN") && !d.contains("MADE_UP")),
            "{detail:?}"
        );
        // Only the Admin may accept them (devices too, until checked by hand).
        for subject in ["host folders tool", "devices jellyfin"] {
            assert_eq!(
                hostwatch::mark_expected(&db, &id, subject, 2, false, 150).unwrap(),
                Err(hostwatch::NotExpected::AdminOnly)
            );
        }
        assert!(
            hostwatch::mark_expected(&db, &id, "strong rights tool", 1, true, 150)
                .unwrap()
                .is_ok()
        );
        // Accepted for these rights only: one more brings it back.
        hostwatch::record(&db, &id, &key, &report(&[], vec![tool.clone()], &[]), 200).unwrap();
        assert!(
            !host(&db, &id)
                .iter()
                .any(|(s, _)| s == "strong rights tool")
        );
        let mut more = tool;
        more.strong_caps.push("SYS_MODULE".into());
        hostwatch::record(&db, &id, &key, &report(&[], vec![more], &[]), 300).unwrap();
        assert!(host(&db, &id).contains(&("strong rights tool".into(), "critical".into())));
    }

    #[test]
    fn an_old_copy_from_an_update_is_not_new_but_its_rights_are_checked() {
        let db = db();
        let (id, key) = watched(&db);
        hostwatch::record(
            &db,
            &id,
            &key,
            &report(&[], vec![risk("app", "app:1")], &[]),
            100,
        )
        .unwrap();
        let mut old = risk("evil-ghostship-old", "evil:1");
        old.privileged = true;
        hostwatch::record(
            &db,
            &id,
            &key,
            &report(&[], vec![risk("app", "app:2"), old], &[]),
            200,
        )
        .unwrap();
        assert_eq!(
            host(&db, &id),
            vec![("privileged evil".into(), "critical".into())]
        );
    }

    #[test]
    fn a_cut_or_unread_report_clears_nothing_and_finds_no_file_gone() {
        let db = db();
        let (id, key) = watched(&db);
        let file = "quadlets/0/a.container";
        hostwatch::record(
            &db,
            &id,
            &key,
            &report(&[22], Vec::new(), &[(file, "aa")]),
            100,
        )
        .unwrap();
        let mut portainer = risk("portainer", "portainer");
        portainer.socket = true;
        hostwatch::record(
            &db,
            &id,
            &key,
            &report(&[22, 23], vec![portainer], &[(file, "aa")]),
            200,
        )
        .unwrap();
        // The new port, the new container, its new image, and its socket.
        assert_eq!(host(&db, &id).len(), 4);
        let later = 200 + conditions::CLEAR_SECONDS + 1;
        // Containers and files couldn't be read: nothing cleared, no file gone.
        let mut unread = report(&[22, 23], Vec::new(), &[]);
        unread.containers = None;
        unread.files = None;
        hostwatch::record(&db, &id, &key, &unread, later).unwrap();
        assert_eq!(host(&db, &id).len(), 4);
        // A cut report: nothing cleared, even what it lists as gone.
        let mut cut = report(&[22], Vec::new(), &[]);
        cut.truncated = true;
        hostwatch::record(&db, &id, &key, &cut, later + 10).unwrap();
        assert_eq!(host(&db, &id).len(), 4);
        // But a cut report still sees a changed file.
        let mut cut = report(&[22], Vec::new(), &[(file, "bb")]);
        cut.truncated = true;
        hostwatch::record(&db, &id, &key, &cut, later + 20).unwrap();
        assert!(host(&db, &id).contains(&(format!("file {file}"), "warning".into())));
    }

    #[test]
    fn pending_values_never_pile_up() {
        let db = db();
        let (id, key) = watched(&db);
        hostwatch::record(&db, &id, &key, &report(&[], Vec::new(), &[]), 100).unwrap();
        let pending = |db: &Connection| -> i64 {
            db.query_row(
                "SELECT COUNT(*) FROM host_watch_known WHERE kind = 'pending'",
                [],
                |row| row.get(0),
            )
            .unwrap()
        };
        for round in 0..5 {
            let paths: Vec<String> = (0..50)
                .map(|n| format!("compose/0/r{round}/{n}/compose.yaml"))
                .collect();
            let files: Vec<(&str, &str)> = paths.iter().map(|p| (p.as_str(), "ab")).collect();
            hostwatch::record(
                &db,
                &id,
                &key,
                &report(&[], Vec::new(), &files),
                200 + round,
            )
            .unwrap();
        }
        assert_eq!(pending(&db), 50);
    }

    #[test]
    fn failed_ssh_logins_cant_be_marked_expected() {
        let db = db();
        let (id, key) = watched(&db);
        let mut busy = report(&[], Vec::new(), &[]);
        hostwatch::record(&db, &id, &key, &busy, 100).unwrap();
        busy.ssh = Some(SshFailures {
            at: 200,
            failed: 50,
            sources: Vec::new(),
        });
        hostwatch::record(&db, &id, &key, &busy, 200).unwrap();
        assert_eq!(
            hostwatch::mark_expected(&db, &id, "ssh", 1, true, 250).unwrap(),
            Err(hostwatch::NotExpected::NotFound)
        );
    }

    #[test]
    fn nothing_can_be_accepted_in_advance() {
        let db = db();
        let (id, key) = watched(&db);
        hostwatch::record(&db, &id, &key, &report(&[22], Vec::new(), &[]), 100).unwrap();
        assert_eq!(
            hostwatch::mark_expected(&db, &id, "port tcp 0.0.0.0:4444", 1, true, 150).unwrap(),
            Err(hostwatch::NotExpected::NotFound)
        );
        hostwatch::record(&db, &id, &key, &report(&[22, 4444], Vec::new(), &[]), 200).unwrap();
        assert_eq!(host(&db, &id).len(), 1);
    }

    #[test]
    fn a_changed_file_warns_until_its_new_version_is_accepted() {
        let db = db();
        let (id, key) = watched(&db);
        let file = "compose/0/media/compose.yaml";
        hostwatch::record(
            &db,
            &id,
            &key,
            &report(&[], Vec::new(), &[(file, "aa")]),
            100,
        )
        .unwrap();
        hostwatch::record(
            &db,
            &id,
            &key,
            &report(&[], Vec::new(), &[(file, "bb")]),
            200,
        )
        .unwrap();
        let subject = format!("file {file}");
        assert_eq!(host(&db, &id), vec![(subject.clone(), "warning".into())]);
        hostwatch::mark_expected(&db, &id, &subject, 1, true, 250)
            .unwrap()
            .unwrap();
        hostwatch::record(
            &db,
            &id,
            &key,
            &report(&[], Vec::new(), &[(file, "bb")]),
            300,
        )
        .unwrap();
        assert!(host(&db, &id).is_empty());
        // Changed again: warned again.
        hostwatch::record(
            &db,
            &id,
            &key,
            &report(&[], Vec::new(), &[(file, "cc")]),
            400,
        )
        .unwrap();
        assert_eq!(host(&db, &id).len(), 1);
    }

    #[test]
    fn failed_ssh_logins_warn_over_the_limit() {
        let db = db();
        let (id, key) = watched(&db);
        let mut quiet = report(&[], Vec::new(), &[]);
        quiet.ssh = Some(SshFailures {
            at: 100,
            failed: 3,
            sources: Vec::new(),
        });
        hostwatch::record(&db, &id, &key, &quiet, 100).unwrap();
        assert!(host(&db, &id).is_empty());
        let mut busy = quiet.clone();
        busy.ssh = Some(SshFailures {
            at: 200,
            failed: 500,
            sources: vec!["203.0.113.5".into(), "<b>x</b>".into()],
        });
        hostwatch::record(&db, &id, &key, &busy, 200).unwrap();
        assert_eq!(host(&db, &id), vec![("ssh".into(), "critical".into())]);
        let detail = &conditions::list(&db, &id).unwrap()[0].detail;
        assert!(
            detail.contains("203.0.113.5") && !detail.contains("<b>"),
            "{detail}"
        );
    }

    #[test]
    fn host_watch_needs_the_hosts_word_and_turning_it_off_forgets() {
        let db = db();
        let (id, key) = paired_machine(&db, "Not watched");
        record_allowed(&db, &id, &key, &["containers".into()], None, 1).unwrap();
        hostwatch::record(&db, &id, &key, &report(&[22], Vec::new(), &[]), 100).unwrap();
        let rows = |db: &Connection| -> i64 {
            db.query_row("SELECT COUNT(*) FROM host_watch_known", [], |row| {
                row.get(0)
            })
            .unwrap()
        };
        assert_eq!(rows(&db), 0);
        record_allowed(&db, &id, &key, &["hostwatch".into()], None, 2).unwrap();
        hostwatch::record(&db, &id, &key, &report(&[22], Vec::new(), &[]), 100).unwrap();
        hostwatch::record(&db, &id, &key, &report(&[22, 23], Vec::new(), &[]), 200).unwrap();
        assert!(rows(&db) > 0 && !host(&db, &id).is_empty());
        // Another key's report is refused.
        assert!(
            !hostwatch::record(
                &db,
                &id,
                &[9u8; KEY_LEN],
                &report(&[], Vec::new(), &[]),
                300
            )
            .unwrap()
        );
        let before = alerts(&db);
        record_allowed(&db, &id, &key, &["stats".into()], None, 3).unwrap();
        assert_eq!(rows(&db), 0);
        assert!(host(&db, &id).is_empty());
        // Turned off on the machine: said so.
        assert_eq!(alerts(&db), before + 1);
    }

    #[test]
    fn pairing_again_starts_a_new_baseline() {
        let db = db();
        let (id, key) = watched(&db);
        hostwatch::record(&db, &id, &key, &report(&[22], Vec::new(), &[]), 100).unwrap();
        assert!(hostwatch::forget(&db, &id).unwrap());
        assert!(!hostwatch::forget(&db, &id).unwrap());
    }
}

#[test]
fn host_watch_away_lines_come_only_from_a_machine_that_allows_it() {
    use ghostship_proto::{AwayItem, AwayKind, AwaySummary, HostChange, conditions::Level};
    let db = db();
    let (id, key) = paired_machine(&db, "Away");
    let summary = |n: u64| AwaySummary {
        id: n,
        seconds: 600,
        items: vec![AwayItem {
            subject: "tcp 0.0.0.0:4444".into(),
            kind: AwayKind::HostWatch {
                what: HostChange::Port,
            },
            worst: Level::Warning,
            first_ago: 500,
            last_ago: 100,
            times: 1,
            still: true,
        }],
        updates: Vec::new(),
    };
    let lines = |db: &Connection| -> i64 {
        db.query_row(
            "SELECT COUNT(*) FROM activity WHERE after LIKE '%new port started listening%'",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0)
    };
    record_allowed(&db, &id, &key, &["stats".into()], None, 1).unwrap();
    record_away(&db, &id, &key, &summary(1), 1000).unwrap();
    assert_eq!(lines(&db), 0);
    record_allowed(
        &db,
        &id,
        &key,
        &["stats".into(), "hostwatch".into()],
        None,
        2,
    )
    .unwrap();
    record_away(&db, &id, &key, &summary(2), 2000).unwrap();
    assert_eq!(lines(&db), 1);
}

#[test]
fn a_container_on_the_home_network_names_its_device() {
    use crate::network::NameSource;
    use ghostship_proto::inventory::{ContainerDetail, ContainerNetwork, NetworkDetail};
    let mut db = db();
    let (machine, key) = paired_machine(&db, "Pi");
    db.execute(
        "UPDATE machines SET allowed = 'devices,sweep' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    let neighbour = |mac: &str, ip: &str, mdns: Option<&str>| ghostship_proto::Neighbour {
        mac: mac.into(),
        ip: ip.into(),
        ptr: None,
        mdns: mdns.map(str::to_string),
        kinds: Vec::new(),
    };
    let pihole = "02:42:c0:a8:01:1e";
    let bridged = "02:42:c0:a8:01:1f";
    let twice = "02:42:c0:a8:01:20";
    let seen = vec![
        neighbour(pihole, "192.168.1.30", Some("something.local")),
        neighbour(bridged, "192.168.1.31", None),
        neighbour(twice, "192.168.1.32", None),
    ];
    assert!(record_devices(&mut db, &machine, &key, &seen, 10).unwrap());
    let container = |name: &str, network: &str, ip: &str| ContainerDetail {
        name: name.into(),
        networks: vec![ContainerNetwork {
            name: network.into(),
            ipv4: Some(ip.into()),
            ipv6: None,
        }],
        ..ContainerDetail::default()
    };
    let containers = vec![
        container("/pihole", "lan", "192.168.1.30"),
        // A bridge address that happens to match is inside the machine.
        container("web", "bridge", "192.168.1.31"),
        container("one", "lan", "192.168.1.32"),
        container("two", "lan", "192.168.1.32"),
        container("<b>bad</b>", "lan", "192.168.1.33"),
    ];
    let networks = vec![
        NetworkDetail {
            name: "lan".into(),
            driver: "macvlan".into(),
            ..NetworkDetail::default()
        },
        NetworkDetail {
            name: "bridge".into(),
            driver: "bridge".into(),
            ..NetworkDetail::default()
        },
    ];
    db.execute(
        "INSERT INTO machine_inventory (machine, at, containers, images, networks, quadlets, truncated)
         VALUES (?1, 10, ?2, '[]', ?3, '[]', 0)",
        rusqlite::params![
            machine,
            serde_json::to_string(&containers).unwrap(),
            serde_json::to_string(&networks).unwrap()
        ],
    )
    .unwrap();
    let get = |db: &Connection, mac: &str| {
        crate::network::list(db, Some(mac))
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
    };
    // The container's name beats multicast DNS; the leading `/` is dropped.
    let found = get(&db, pihole);
    assert_eq!(found.reported.as_deref(), Some("pihole"));
    assert_eq!(found.reported_by, Some(NameSource::Container("Pi".into())));
    // It says which machine and container, for a link to the container's page.
    assert_eq!(
        found.container.as_ref().map(|(_, name)| name.as_str()),
        Some("pihole")
    );
    assert_eq!(get(&db, bridged).container, None);
    assert_eq!(get(&db, bridged).reported, None);
    assert_eq!(get(&db, twice).reported, None, "two containers, no name");
    // Pi-hole's own record still beats it.
    db.execute(
        "INSERT INTO app_connections (name, kind, address, created_at) VALUES ('Pi-hole', 'pihole', 'http://192.168.104.2', 1)",
        [],
    )
    .unwrap();
    let connection = db.last_insert_rowid();
    let record = crate::integrations::devices::Device {
        mac: pihole.into(),
        name: Some("dns".into()),
        ips: Vec::new(),
        kind: None,
        uplink: None,
        signal: None,
        maker: None,
        name_from: None,
        seen_ago: Some(0),
        announced: Vec::new(),
        now: Default::default(),
    };
    crate::network::record(&mut db, &format!("connection:{connection}"), &[record], 5).unwrap();
    let found = get(&db, pihole);
    assert_eq!(found.reported.as_deref(), Some("dns"));
    assert_eq!(
        found.reported_by,
        Some(NameSource::Source("Pi-hole".into()))
    );
}

#[test]
fn a_known_device_that_changes_its_name_or_maker_alerts() {
    let mut db = db();
    db.execute(
        "INSERT INTO app_connections (name, kind, address, created_at) VALUES ('Pi-hole', 'pihole', 'http://192.168.104.2', 1)",
        [],
    )
    .unwrap();
    let source = format!("connection:{}", db.last_insert_rowid());
    let device =
        |mac: &str, name: Option<&str>, maker: Option<&str>| crate::integrations::devices::Device {
            mac: mac.into(),
            name: name.map(str::to_string),
            ips: Vec::new(),
            kind: None,
            uplink: None,
            signal: None,
            maker: maker.map(str::to_string),
            name_from: None,
            seen_ago: Some(0),
            announced: Vec::new(),
            now: Default::default(),
        };
    let alerts = |db: &Connection| -> Vec<String> {
        db.prepare("SELECT subject FROM event_outbox WHERE kind = 'device_changed' ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let known = "3c:22:fb:00:00:01";
    let other = "3c:22:fb:00:00:02";
    crate::network::record(
        &mut db,
        &source,
        &[
            device(known, Some("nas"), Some("Synology")),
            device(other, Some("tv"), None),
        ],
        10,
    )
    .unwrap();
    db.execute(
        "UPDATE network_devices SET known = 1 WHERE mac = ?1",
        [known],
    )
    .unwrap();
    // Same again, or a name only in another case, or the name left out: no alert.
    crate::network::record(
        &mut db,
        &source,
        &[
            device(known, Some("NAS"), Some("Synology")),
            device(other, Some("tv2"), None),
        ],
        20,
    )
    .unwrap();
    crate::network::record(&mut db, &source, &[device(known, None, None)], 30).unwrap();
    assert!(alerts(&db).is_empty(), "{:?}", alerts(&db));
    // Back with both, then a new name and a new maker: two alerts, and the
    // unknown device's rename none.
    crate::network::record(
        &mut db,
        &source,
        &[device(known, Some("nas"), Some("Synology"))],
        40,
    )
    .unwrap();
    crate::network::record(
        &mut db,
        &source,
        &[device(known, Some("printer"), Some("Unknown Ltd"))],
        50,
    )
    .unwrap();
    let said = alerts(&db);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].contains("printer") && said[0].contains("nas"));
    assert!(said[1].contains("Unknown Ltd") && said[1].contains("Synology"));
}

#[test]
fn a_known_device_gone_for_the_chosen_days_alerts_once() {
    let mut db = db();
    db.execute(
        "INSERT INTO app_connections (name, kind, address, created_at) VALUES ('Pi-hole', 'pihole', 'http://192.168.104.2', 1)",
        [],
    )
    .unwrap();
    let source = format!("connection:{}", db.last_insert_rowid());
    let device = |mac: &str| crate::integrations::devices::Device {
        mac: mac.into(),
        name: None,
        ips: Vec::new(),
        kind: None,
        uplink: None,
        signal: None,
        maker: None,
        name_from: None,
        seen_ago: Some(0),
        announced: Vec::new(),
        now: Default::default(),
    };
    let day = 86_400;
    let (phone, stranger, here) = (
        "3c:22:fb:00:00:01",
        "3c:22:fb:00:00:02",
        "3c:22:fb:00:00:03",
    );
    crate::network::record(
        &mut db,
        &source,
        &[device(phone), device(stranger), device(here)],
        0,
    )
    .unwrap();
    for mac in [phone, here] {
        db.execute("UPDATE network_devices SET known = 1 WHERE mac = ?1", [mac])
            .unwrap();
    }
    let gone = |db: &Connection| -> i64 {
        db.query_row(
            "SELECT COUNT(*) FROM event_outbox WHERE kind = 'device_gone'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    // Off by default.
    crate::network::record(&mut db, &source, &[device(here)], 5 * day).unwrap();
    assert_eq!(crate::network::alert_gone(&mut db, 5 * day).unwrap(), 0);
    assert!(!crate::network::set_gone_days(&db, 91).unwrap());
    assert!(crate::network::set_gone_days(&db, 3).unwrap());
    // The known phone is alerted once; the unknown device and the one still
    // here are not.
    assert_eq!(crate::network::alert_gone(&mut db, 5 * day).unwrap(), 1);
    assert_eq!(crate::network::alert_gone(&mut db, 5 * day).unwrap(), 0);
    assert_eq!(gone(&db), 1);
    // When nothing has looked for an hour, nobody is said to be gone.
    crate::network::record(&mut db, &source, &[device(phone)], 6 * day).unwrap();
    assert_eq!(crate::network::alert_gone(&mut db, 20 * day).unwrap(), 0);
    // Seen again, then away again: a second alert.
    crate::network::record(&mut db, &source, &[device(here)], 20 * day).unwrap();
    assert_eq!(crate::network::alert_gone(&mut db, 20 * day).unwrap(), 1);
    assert_eq!(gone(&db), 2);
}

#[test]
fn a_machine_adds_ipv6_addresses_to_devices_it_sees() {
    let mut db = db();
    let (machine, key) = paired_machine(&db, "Pi");
    db.execute(
        "UPDATE machines SET allowed = 'devices' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    let nas = "3c:22:fb:00:00:01";
    let neighbour = |ip: &str| ghostship_proto::Neighbour {
        mac: nas.into(),
        ip: ip.into(),
        ptr: None,
        mdns: None,
        kinds: Vec::new(),
    };
    let mut seen = vec![neighbour("2001:db8::1"), neighbour("192.168.1.20")];
    // Link-local, multicast and loopback are left out.
    seen.extend(["fe80::1", "ff02::1", "::1"].map(neighbour));
    // A flood of new private addresses is cut.
    seen.extend((2..20).map(|n| neighbour(&format!("2001:db8::{n}"))));
    assert!(record_devices(&mut db, &machine, &key, &seen, 10).unwrap());
    let found = crate::network::list(&db, Some(nas))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(found.ips.first().map(String::as_str), Some("192.168.1.20"));
    assert!(found.ips.contains(&"2001:db8::1".to_string()));
    assert!(
        !found
            .ips
            .iter()
            .any(|ip| ip.starts_with("fe80") || ip.starts_with("ff02") || ip == "::1")
    );
    assert!(found.ips.len() <= 6, "{:?}", found.ips);
}

mod units {
    use super::*;
    use crate::machines::units::{Row, cleaned, record, unit_found};
    use ghostship_proto::units::Unit;

    fn unit(name: &str, active: &str) -> Unit {
        Unit {
            name: name.into(),
            description: "A service".into(),
            load: "loaded".into(),
            active: active.into(),
            sub: "x".into(),
            since: 50,
        }
    }

    fn row(name: &str, active: &str) -> Row {
        cleaned(&[unit(name, active)]).remove(0)
    }

    fn allowing(db: &Connection, words: &[&str]) -> (String, [u8; KEY_LEN]) {
        let (id, key) = paired_machine(db, "Media");
        let words: Vec<String> = words.iter().map(|w| (*w).to_string()).collect();
        record_allowed(db, &id, &key, &words, None, 1).unwrap();
        (id, key)
    }

    fn alerts(db: &Connection, id: &str) -> Vec<String> {
        conditions::list(db, id)
            .unwrap()
            .into_iter()
            .filter(|c| c.kind == "unit")
            .map(|c| c.detail)
            .collect()
    }

    #[test]
    fn only_a_hello_listing_units_is_sent_units_wanted() {
        let hello = |features: &[&str]| FromGhostship::Hello {
            version: "1".into(),
            hostname: "h".into(),
            os: "L".into(),
            arch: "x".into(),
            allowed: vec!["units".into()],
            features: features.iter().map(|word| (*word).to_string()).collect(),
            seat: None,
            details: None,
        };
        assert!(crate::machines::units::understood(&hello(&[
            "names", "units"
        ])));
        assert!(!crate::machines::units::understood(&hello(&["names"])));
        assert!(!crate::machines::units::understood(&hello(&[])));
        assert!(!crate::machines::units::understood(
            &FromGhostship::Forgotten
        ));
    }

    #[test]
    fn a_report_is_kept_cleaned_and_limited() {
        let db = db();
        let (id, key) = allowing(&db, &["units"]);
        let mut report: Vec<Unit> = (0..30)
            .map(|n| unit(&format!("app{n}.service"), "active"))
            .collect();
        report.push(unit("sshd.service", "active"));
        report[0].description = format!("bad\n\u{202e}{}", "x".repeat(300));
        report[1].active = "Active; DROP".into();
        report[2].name = "app0.service".into();
        assert!(record(&db, &id, &key, &report, 100).unwrap());
        let kept = crate::machines::units::list(&db, &id).unwrap();
        assert_eq!(kept.len(), 16, "at most 16 rows");
        assert!(kept.iter().all(|r| r.name != "sshd.service"));
        let first = kept.iter().find(|r| r.name == "app0.service").unwrap();
        assert_eq!(first.description.chars().count(), 80);
        assert!(!first.description.contains('\u{202e}'));
        let second = kept.iter().find(|r| r.name == "app1.service").unwrap();
        assert_eq!(second.active, "unknown");
        // Replaced on each report.
        record(&db, &id, &key, &[unit("only.service", "active")], 200).unwrap();
        assert_eq!(crate::machines::units::list(&db, &id).unwrap().len(), 1);
        // Another machine's key stores nothing.
        let other = [9u8; KEY_LEN];
        assert!(!record(&db, &id, &other, &[unit("x.service", "active")], 300).unwrap());
    }

    #[test]
    fn nothing_is_kept_without_the_word_and_rows_go_with_it_or_the_machine() {
        let db = db();
        let (id, key) = allowing(&db, &["stats"]);
        record(&db, &id, &key, &[unit("a.service", "active")], 100).unwrap();
        assert!(crate::machines::units::list(&db, &id).unwrap().is_empty());
        record_allowed(&db, &id, &key, &["units".into()], None, 101).unwrap();
        record(&db, &id, &key, &[unit("a.service", "failed")], 102).unwrap();
        assert_eq!(crate::machines::units::list(&db, &id).unwrap().len(), 1);
        assert_eq!(alerts(&db, &id).len(), 1);
        // No longer allowed: rows and the alert go.
        record_allowed(&db, &id, &key, &["stats".into()], None, 103).unwrap();
        assert!(crate::machines::units::list(&db, &id).unwrap().is_empty());
        assert!(alerts(&db, &id).is_empty());
        record_allowed(&db, &id, &key, &["units".into()], None, 104).unwrap();
        record(&db, &id, &key, &[unit("a.service", "active")], 105).unwrap();
        remove(&db, &id).unwrap();
        let left: i64 = db
            .query_row("SELECT count(*) FROM machine_units", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn failed_alerts_and_a_stop_by_itself_alerts_but_not_every_inactive_unit() {
        let running = row("a.service", "active");
        let failed = row("a.service", "failed");
        let stopped = row("a.service", "inactive");
        assert!(unit_found(Some(&running), &failed, false, false).is_some());
        assert!(unit_found(None, &failed, false, false).is_some());
        // Stopped by itself: was running a report ago.
        assert!(unit_found(Some(&running), &stopped, false, false).is_some());
        // Never seen running, or stopped by Bottleship: no alert.
        assert!(unit_found(None, &stopped, false, false).is_none());
        assert!(unit_found(Some(&stopped), &stopped, false, false).is_none());
        assert!(unit_found(Some(&running), &stopped, false, true).is_none());
        // Once alerted it stays flagged while stopped.
        assert!(unit_found(Some(&stopped), &stopped, true, false).is_some());
        // A name systemd doesn't have is not an alert.
        let mut gone = row("a.service", "inactive");
        gone.load = "not-found".into();
        assert!(unit_found(Some(&running), &gone, false, false).is_none());
        assert!(unit_found(Some(&running), &row("a.service", "active"), true, false).is_none());
    }

    #[test]
    fn a_failure_alerts_once_and_a_stop_from_bottleship_does_not() {
        let db = db();
        let (id, key) = allowing(&db, &["units"]);
        record(&db, &id, &key, &[unit("a.service", "active")], 100).unwrap();
        assert!(alerts(&db, &id).is_empty());
        // Fails: one alert, however many reports say so.
        for at in [110, 120, 130] {
            record(&db, &id, &key, &[unit("a.service", "failed")], at).unwrap();
        }
        assert_eq!(alerts(&db, &id).len(), 1);
        let said: i64 = db
            .query_row(
                "SELECT count(*) FROM event_outbox WHERE subject LIKE '%a.service%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(said, 1);
        // Running again for the clearing time: it clears.
        record(&db, &id, &key, &[unit("a.service", "active")], 140).unwrap();
        record(
            &db,
            &id,
            &key,
            &[unit("a.service", "active")],
            140 + conditions::CLEAR_SECONDS + 1,
        )
        .unwrap();
        assert!(alerts(&db, &id).is_empty());
        // Stopped from Bottleship: no alert.
        crate::machines::units::note_asked(&id, "a.service", 1000);
        record(&db, &id, &key, &[unit("a.service", "inactive")], 1000).unwrap();
        assert!(alerts(&db, &id).is_empty());
        // A running report from before the ask (since 50) doesn't clear it.
        record(&db, &id, &key, &[unit("a.service", "active")], 1005).unwrap();
        let mut again = unit("a.service", "inactive");
        again.since = 1006;
        record(&db, &id, &key, &[again], 1006).unwrap();
        assert!(
            alerts(&db, &id).is_empty(),
            "a stale report cleared the ask"
        );
        // Started after the ask (since 1010): the ask is over.
        let mut up = unit("a.service", "active");
        up.since = 1010;
        record(&db, &id, &key, &[up], 1010).unwrap();
        // Then stopped from outside: an alert.
        record(&db, &id, &key, &[unit("a.service", "inactive")], 1020).unwrap();
        assert_eq!(alerts(&db, &id).len(), 1);
    }

    /// #185: a restart on a machine whose clock is behind Bottleship's
    /// reports the unit running "since" before the ask; once Ghostship has
    /// answered, that report still ends the ask, so a later stop by itself is
    /// told.
    #[test]
    fn an_answered_restart_ends_the_ask_whatever_the_machines_clock_says() {
        let db = db();
        let (id, key) = allowing(&db, &["units"]);
        record(&db, &id, &key, &[unit("b.service", "active")], 100).unwrap();
        crate::machines::units::note_asked(&id, "b.service", 2000);
        // Running again, "since" 50 by the machine's slow clock: not yet
        // answered, so it is taken for a report from before the action.
        record(&db, &id, &key, &[unit("b.service", "active")], 2001).unwrap();
        record(&db, &id, &key, &[unit("b.service", "inactive")], 2002).unwrap();
        assert!(alerts(&db, &id).is_empty(), "the ask ended too early");
        // Answered, then running (still "since" 50): the ask is over.
        crate::machines::units::answered_asked(&id, "b.service");
        record(&db, &id, &key, &[unit("b.service", "active")], 2003).unwrap();
        record(&db, &id, &key, &[unit("b.service", "inactive")], 2004).unwrap();
        assert_eq!(alerts(&db, &id).len(), 1, "a real stop went untold");
    }
}

/// #81: the machine's own addresses are kept from its readings, only real
/// addresses, written in one standard form; a reading without them clears
/// them.
#[test]
fn a_machines_own_addresses_are_kept_from_its_readings() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let own = |db: &Connection| -> String {
        db.query_row(
            "SELECT own_addresses FROM machines WHERE id = ?1",
            [&id],
            |row| row.get(0),
        )
        .unwrap()
    };
    let mut first = stats(10.0, 200, 50, 40.0);
    first.addresses = vec![
        "192.168.1.10".into(),
        "FD00:0:0:0:0:0:0:10".into(),
        "not an address".into(),
        "<script>".into(),
    ];
    record_stats(&db, &id, &key, &first, 1000).unwrap();
    assert_eq!(own(&db), "192.168.1.10\nfd00::10");
    record_stats(&db, &id, &key, &stats(10.0, 200, 50, 40.0), 2000).unwrap();
    assert_eq!(own(&db), "");
}

#[test]
fn with_intrusion_alerts_off_a_report_stores_nothing_but_the_machine_is_still_seen() {
    use ghostship_proto::{SecurityEvent, SecurityKind, SecurityReport, SuricataHealth};
    let db = db();
    crate::features::Features {
        security: false,
        ..crate::features::Features::ALL
    }
    .write(&db)
    .unwrap();
    let (machine, _) = add(&db, "Media server", 1).unwrap().unwrap();
    db.execute(
        "UPDATE machines SET ghostship_key = zeroblob(32), allowed = 'stats,suricata'
          WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    let key = [0u8; KEY_LEN];
    let report = SecurityReport {
        events: vec![SecurityEvent {
            kind: SecurityKind::Alert,
            at: 50,
            signature_id: 9_000_001,
            signature: "Bottleship test".into(),
            category: String::new(),
            severity: 1,
            proto: "TCP".into(),
            src_ip: "203.0.113.5".into(),
            src_port: Some(1),
            dest_ip: "192.168.1.2".into(),
            dest_port: Some(2),
            in_iface: "eth0".into(),
        }],
        repeats: Vec::new(),
        more: 0,
        refused: 0,
        health: Some(SuricataHealth {
            packets: 10,
            ..SuricataHealth::default()
        }),
    };
    assert!(record_security(&db, &machine, &key, &report, 100).unwrap());
    for table in [
        "security_alerts",
        "security_alert_counts",
        "suricata_health",
    ] {
        let rows: i64 = db
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(rows, 0, "{table}");
    }
    // The machine's last sight is kept, not rolled back (review of #301).
    let seen_at: Option<i64> = db
        .query_row(
            "SELECT last_seen FROM machines WHERE id = ?1",
            [&machine],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(seen_at, Some(100));
    // Still refused for a wrong key.
    assert!(!record_security(&db, &machine, &[1u8; KEY_LEN], &report, 100).unwrap());
}

#[test]
fn limits_are_kept_per_machine_checked_and_reset() {
    use limits::{Kind, Limits, Pair};
    let db = db();
    let (id, _) = paired_machine(&db, "Box");
    assert_eq!(limits::get(&db, &id).unwrap(), Limits::standard());
    let own = Pair {
        warning: 70.0,
        critical: 80.0,
    };
    assert!(limits::set(&db, &id, Kind::Disk, own).unwrap());
    let kept = limits::get(&db, &id).unwrap();
    assert_eq!(kept.disk, own);
    assert_eq!(kept.cpu, Kind::Cpu.standard(), "the others stay standard");
    // Refused: critical not above warning, nothing, past the most, not a number.
    for (kind, warning, critical) in [
        (Kind::Disk, 90.0, 90.0),
        (Kind::Disk, 0.0, 50.0),
        (Kind::Cpu, 50.0, 101.0),
        (Kind::Hot, 60.0, 151.0),
        (Kind::Memory, f64::NAN, 90.0),
    ] {
        let pair = Pair { warning, critical };
        assert!(!limits::set(&db, &id, kind, pair).unwrap());
    }
    assert_eq!(limits::get(&db, &id).unwrap().disk, own);
    // Setting the standard ones again forgets the choice.
    assert!(limits::set(&db, &id, Kind::Disk, Kind::Disk.standard()).unwrap());
    assert_eq!(limits::get(&db, &id).unwrap(), Limits::standard());
    limits::set(&db, &id, Kind::Hot, own).unwrap();
    limits::reset(&db, &id).unwrap();
    assert_eq!(limits::get(&db, &id).unwrap(), Limits::standard());
}

#[test]
fn a_machines_own_limits_decide_when_it_alerts() {
    use limits::{Kind, Pair};
    let events = |db: &Connection| -> i64 {
        db.query_row(
            "SELECT COUNT(*) FROM event_outbox WHERE subject LIKE '%processor%'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    let run = |db: &Connection, id: &str, key: &[u8; KEY_LEN]| {
        for step in 0..70 {
            record_stats(db, id, key, &stats(95.0, 200, 50, 40.0), 2000 + step * 10).unwrap();
        }
    };
    // The standard limit (90) is passed by 95 held eleven minutes.
    let db_standard = db();
    let (id, key) = paired_machine(&db_standard, "Box");
    run(&db_standard, &id, &key);
    assert_eq!(events(&db_standard), 1);
    // This machine's owner allows it to run hotter: 96 and 99.
    let db_own = db();
    let (id, key) = paired_machine(&db_own, "Box");
    let own = Pair {
        warning: 96.0,
        critical: 99.0,
    };
    limits::set(&db_own, &id, Kind::Cpu, own).unwrap();
    run(&db_own, &id, &key);
    assert_eq!(events(&db_own), 0);
}

#[test]
fn load_and_network_traffic_held_for_ten_minutes_alert_by_the_limits_set() {
    use limits::{Kind, Pair};
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let busy = |db: &Connection, subject: &str| -> Option<conditions::Level> {
        conditions::list(db, &id)
            .unwrap()
            .into_iter()
            .find(|c| c.kind == "busy" && c.subject == subject)
            .map(|c| c.level)
    };
    let reading = |load: f32, megabytes: u64| {
        let mut stats = stats(10.0, 200, 50, 40.0);
        stats.load = [load, 0.0, 0.0];
        stats.network = vec![ghostship_proto::NetworkRate {
            name: "eth0".into(),
            receive: megabytes << 20,
            send: 0,
            signal: None,
        }];
        stats
    };
    // Four cores and a load of 8 is 200 % of them: critical when held; the
    // standard network limit (1000 MB/s) is nowhere near 150 MB/s.
    for step in 0..70 {
        record_stats(&db, &id, &key, &reading(8.0, 150), 2000 + step * 10).unwrap();
    }
    assert_eq!(busy(&db, "load"), Some(conditions::Level::Critical));
    assert_eq!(busy(&db, "network"), None);
    // The owner says 100 and 200 MB/s: 150 held is a warning.
    let own = Pair {
        warning: 100.0,
        critical: 200.0,
    };
    limits::set(&db, &id, Kind::Network, own).unwrap();
    for step in 70..140 {
        record_stats(&db, &id, &key, &reading(8.0, 150), 2000 + step * 10).unwrap();
    }
    assert_eq!(busy(&db, "network"), Some(conditions::Level::Warning));
    // A quiet machine clears both once it stays quiet.
    for step in 140..260 {
        record_stats(&db, &id, &key, &reading(0.2, 1), 2000 + step * 10).unwrap();
    }
    assert_eq!(busy(&db, "load"), None);
    assert_eq!(busy(&db, "network"), None);
}

#[test]
fn cores_fans_and_batteries_are_kept_tamed() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let mut reading = stats(10.0, 200, 50, 40.0);
    reading.cpu_cores = vec![f32::NAN, 250.0, 40.0];
    reading.fans = (0..40)
        .map(|n| ghostship_proto::Fan {
            name: format!("fan\u{7}{n}"),
            rpm: u32::MAX,
        })
        .collect();
    reading.batteries = vec![ghostship_proto::Battery {
        name: "BAT0".into(),
        percent: f32::INFINITY,
        state: "Discharging and a very long word indeed".into(),
    }];
    record_stats(&db, &id, &key, &reading, 1000).unwrap();
    let kept = readings(&db, &id, 0).unwrap().pop().unwrap();
    assert_eq!(kept.cpu_cores, vec![0.0, 100.0, 40.0]);
    assert_eq!(kept.fans.len(), ghostship_proto::MAX_FANS);
    assert!(kept.fans.iter().all(|fan| fan.rpm == 100_000));
    assert!(kept.fans.iter().all(|fan| !fan.name.contains('\u{7}')));
    assert_eq!(kept.batteries[0].percent, 0.0);
    assert!(kept.batteries[0].state.chars().count() <= 20);
}

#[test]
fn a_battery_running_down_alerts_and_a_charging_one_does_not() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let battery = |percent: f32, state: &str| {
        let mut reading = stats(10.0, 200, 50, 40.0);
        reading.batteries = vec![ghostship_proto::Battery {
            name: "BAT0".into(),
            percent,
            state: state.into(),
        }];
        reading
    };
    let level = |db: &Connection| {
        conditions::list(db, &id)
            .unwrap()
            .into_iter()
            .find(|c| c.kind == "battery")
            .map(|c| c.level)
    };
    record_stats(&db, &id, &key, &battery(18.0, "Discharging"), 1000).unwrap();
    assert_eq!(level(&db), Some(conditions::Level::Warning));
    record_stats(&db, &id, &key, &battery(8.0, "Discharging"), 1010).unwrap();
    assert_eq!(level(&db), Some(conditions::Level::Critical));
    // On the charger it is no problem, however low; an alert clears after five quiet minutes.
    record_stats(&db, &id, &key, &battery(8.0, "Charging"), 1020).unwrap();
    record_stats(&db, &id, &key, &battery(8.0, "Charging"), 1400).unwrap();
    assert_eq!(level(&db), None);
    // A number that isn't one says nothing.
    record_stats(&db, &id, &key, &battery(f32::NAN, "Discharging"), 1410).unwrap();
    assert_eq!(level(&db), None);
}

#[test]
fn minutes_held_are_kept_and_decide_how_soon_a_busy_machine_alerts() {
    use limits::{Kind, Pair};
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let cpu = |db: &Connection| {
        conditions::list(db, &id)
            .unwrap()
            .into_iter()
            .find(|c| c.kind == "busy" && c.subject == "cpu")
            .map(|c| c.level)
    };
    // Busy for four minutes: not enough for the standard ten.
    for step in 0..25 {
        record_stats(
            &db,
            &id,
            &key,
            &stats(95.0, 200, 50, 40.0),
            2000 + step * 10,
        )
        .unwrap();
    }
    assert_eq!(cpu(&db), None);
    // The owner asks for three minutes: the same four minutes now alert.
    let standard = Kind::Cpu.standard();
    assert!(limits::set_with(&db, &id, Kind::Cpu, standard, 3).unwrap());
    assert_eq!(limits::get(&db, &id).unwrap().minutes(Kind::Cpu), 3);
    record_stats(&db, &id, &key, &stats(95.0, 200, 50, 40.0), 2300).unwrap();
    assert_eq!(cpu(&db), Some(conditions::Level::Warning));
    // Setting only the numbers later leaves the minutes alone; standard
    // numbers and standard minutes together are not kept at all.
    let own = Pair {
        warning: 80.0,
        critical: 95.0,
    };
    assert!(limits::set(&db, &id, Kind::Cpu, own).unwrap());
    assert_eq!(limits::get(&db, &id).unwrap().minutes(Kind::Cpu), 3);
    assert!(limits::set_with(&db, &id, Kind::Cpu, standard, 10).unwrap());
    assert_eq!(limits::get(&db, &id).unwrap(), limits::Limits::standard());
    // Disk use has no minutes, and an hour is the most.
    assert!(!limits::set_with(&db, &id, Kind::Disk, Kind::Disk.standard(), 5).unwrap());
    assert!(!limits::set_with(&db, &id, Kind::Cpu, own, 61).unwrap());
}

#[test]
fn a_pool_that_is_not_healthy_alerts_and_is_kept_tamed() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let pool = |name: &str, kind: &str, health: &str, errors: u64| ghostship_proto::Pool {
        name: name.into(),
        kind: kind.into(),
        health: health.into(),
        used: 900,
        total: 100,
        errors,
    };
    let level = |db: &Connection, subject: &str| {
        conditions::list(db, &id)
            .unwrap()
            .into_iter()
            .find(|c| c.kind == "pool" && c.subject == subject)
            .map(|c| c.level)
    };
    let mut reading = stats(10.0, 200, 50, 40.0);
    reading.pools = vec![
        pool("tank", "zfs", "ONLINE", 0),
        pool("backup", "zfs", "degraded", 0),
        pool("vault", "btrfs", "ERRORS", 3),
        pool("gone", "zfs", "FAULTED", 0),
    ];
    record_stats(&db, &id, &key, &reading, 1000).unwrap();
    assert_eq!(level(&db, "tank"), None);
    assert_eq!(level(&db, "backup"), Some(conditions::Level::Warning));
    assert_eq!(level(&db, "vault"), Some(conditions::Level::Warning));
    assert_eq!(level(&db, "gone"), Some(conditions::Level::Critical));
    // Used is never above the total, and the words are tidied.
    let kept = readings(&db, &id, 0).unwrap().pop().unwrap();
    assert_eq!(kept.pools.len(), 4);
    assert!(kept.pools.iter().all(|pool| pool.used <= pool.total));
    assert_eq!(kept.pools[1].health, "DEGRADED");
    // Healthy again: it clears after the quiet minutes.
    reading.pools = vec![pool("backup", "zfs", "ONLINE", 0)];
    record_stats(&db, &id, &key, &reading, 1010).unwrap();
    record_stats(&db, &id, &key, &reading, 1400).unwrap();
    assert_eq!(level(&db, "backup"), None);
    assert_eq!(level(&db, "gone"), None);
}

#[test]
fn a_short_spike_shows_in_the_highest_and_is_smoothed_in_the_average() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    // A quiet hour with one busy minute in it.
    for step in 0..60 {
        let cpu = if step == 30 { 95.0 } else { 5.0 };
        record_stats(
            &db,
            &id,
            &key,
            &stats(cpu, 200, 50, 40.0),
            100_000 + step * 60,
        )
        .unwrap();
    }
    let top = |pick| {
        readings_picked(&db, &id, 0, i64::MAX, 3600, pick)
            .unwrap()
            .iter()
            .map(|r| r.cpu)
            .fold(0.0_f64, f64::max)
    };
    assert!(top(Pick::Highest) > 90.0, "the spike shows");
    assert!(top(Pick::Average) < 20.0, "the average smooths it");
    assert_eq!(Pick::from_key("highest"), Pick::Highest);
    assert_eq!(Pick::from_key("nonsense"), Pick::Average);
}

#[test]
fn long_ranges_are_thinned_but_keep_the_newest_reading() {
    use range::Range;
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    // A reading every ten seconds for two hours.
    for step in 0..720 {
        record_stats(
            &db,
            &id,
            &key,
            &stats(10.0, 200, 50, 40.0),
            10_000 + step * 10,
        )
        .unwrap();
    }
    let now = 10_000 + 719 * 10;
    let whole =
        readings_thinned(&db, &id, now - Range::Hour.seconds(), Range::Hour.bucket()).unwrap();
    assert!(whole.len() >= 359, "an hour is kept whole: {}", whole.len());
    let thin = readings_thinned(&db, &id, 0, Range::Week.bucket()).unwrap();
    assert!(thin.len() <= 10, "a week is thinned: {}", thin.len());
    assert_eq!(thin.last().map(|r| r.at), Some(now), "the newest is kept");
    assert!(thin.windows(2).all(|pair| pair[0].at < pair[1].at));
    assert_eq!(Range::from_key("six"), Range::SixHours);
    assert_eq!(Range::from_key("nonsense"), Range::Day);
    assert!(readings_thinned(&db, "nobody", 0, 60).unwrap().is_empty());
}

#[test]
fn a_network_check_that_keeps_failing_alerts_and_clears_when_it_works() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let check = |ok: bool, failures: u32| ghostship_proto::Check {
        name: "Web".into(),
        kind: "http".into(),
        ok,
        millis: 40,
        detail: "HTTP 503".into(),
        failures,
    };
    let level = |db: &Connection| {
        conditions::list(db, &id)
            .unwrap()
            .into_iter()
            .find(|c| c.kind == "check")
            .map(|c| c.level)
    };
    let send = |checks: Vec<ghostship_proto::Check>, at: i64| {
        let mut reading = stats(10.0, 200, 50, 40.0);
        reading.checks = checks;
        record_stats(&db, &id, &key, &reading, at).unwrap();
    };
    send(vec![check(false, 2)], 1000);
    assert_eq!(level(&db), None, "two failures are not enough");
    send(vec![check(false, 3)], 1060);
    assert_eq!(level(&db), Some(conditions::Level::Warning));
    send(vec![check(false, 10)], 1120);
    assert_eq!(level(&db), Some(conditions::Level::Critical));
    send(vec![check(true, 0)], 1180);
    send(vec![check(true, 0)], 1500);
    assert_eq!(level(&db), None);
    // Tamed: an unknown kind is a TCP one, and the lists are capped.
    let mut many = check(true, 0);
    many.kind = "carrier pigeon".into();
    send(vec![many; 40], 1560);
    let kept = readings(&db, &id, 0).unwrap().pop().unwrap();
    assert_eq!(kept.checks.len(), ghostship_proto::MAX_CHECKS);
    assert_eq!(kept.checks[0].kind, "tcp");
}

#[test]
fn waiting_package_updates_are_kept_and_an_older_machine_says_nothing() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    record_stats(&db, &id, &key, &stats(10.0, 200, 50, 40.0), 1000).unwrap();
    assert_eq!(readings(&db, &id, 0).unwrap()[0].updates, None);
    let mut reading = stats(10.0, 200, 50, 40.0);
    reading.updates = Some(ghostship_proto::Updates {
        count: 7,
        security: 99,
    });
    record_stats(&db, &id, &key, &reading, 1010).unwrap();
    let kept = readings(&db, &id, 0).unwrap().pop().unwrap();
    assert_eq!(
        kept.updates,
        Some(ghostship_proto::Updates {
            count: 7,
            security: 7
        })
    );
}

/// What Ghostship says about a container besides its name (its passed-on labels, that it is
/// protected, that it was killed for memory) is kept, cut to size, not thrown away.
#[test]
fn a_stored_container_keeps_its_labels_protection_and_memory_kill() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let list = vec![Container {
        oom_killed: true,
        pod: None,
        protected: true,
        labels: vec![
            ("group".into(), "media".into()),
            ("name".into(), "x".repeat(900)),
        ],
        name: "jellyfin".into(),
        image: "jellyfin/jellyfin".into(),
        state: "exited".into(),
        status: "Exited (137)".into(),
        health: None,
        ports: Vec::new(),
    }];
    record_containers(&db, &id, &key, &list, 100).unwrap();
    let machine = get(&db, &id).unwrap().unwrap();
    let one = &machine.containers[0];
    assert_eq!(one.label("group"), Some("media"));
    assert!(one.protected && one.oom_killed);
    let name = one.label("name").unwrap();
    assert!(
        name.len() <= ghostship_proto::labels::MAX_VALUE,
        "cut to size"
    );
}

#[test]
fn a_container_problem_keeps_the_last_good_list_and_a_good_read_clears_it() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let list = vec![Container {
        oom_killed: false,
        pod: None,
        protected: false,
        labels: Vec::new(),
        name: "jellyfin".into(),
        image: "jellyfin/jellyfin".into(),
        state: "running".into(),
        status: "Up".into(),
        health: None,
        ports: Vec::new(),
    }];
    record_containers(&db, &id, &key, &list, 100).unwrap();
    // It can't read them now: the list stays, the reason is kept (and cut).
    let long = "x".repeat(900);
    assert!(record_container_problem(&db, &id, &key, &long, 200).unwrap());
    let machine = get(&db, &id).unwrap().unwrap();
    assert_eq!(machine.containers.len(), 1, "an error never wipes the list");
    assert_eq!(machine.containers_at, Some(100), "so the list reads as old");
    assert_eq!(
        machine.containers_problem.as_deref().map(str::len),
        Some(300)
    );
    // A wrong key changes nothing.
    assert!(!record_container_problem(&db, &id, &[9; KEY_LEN], "no", 300).unwrap());
    // A good read clears the reason.
    record_containers(&db, &id, &key, &list, 400).unwrap();
    let machine = get(&db, &id).unwrap().unwrap();
    assert_eq!(machine.containers_problem, None);
    assert_eq!(machine.containers_at, Some(400));
}

/// #549: the facts about a refused socket are longer than the sentence's own
/// 300-character limit; they are kept in a column of their own, and a good
/// read clears both.
#[test]
fn a_refused_socket_problem_with_its_facts_is_kept_in_two_columns() {
    use ghostship_proto::trouble::{
        Id, REFUSED, SocketAccount, SocketFacts, SocketFile, with_facts,
    };
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let id_of = |id: u32, name: &str| Id {
        id,
        name: Some(name.to_string()),
    };
    let facts = SocketFacts {
        socket: "/run/podman/podman.sock".into(),
        account: Some(SocketAccount {
            user: id_of(1000, "ghostship"),
            groups: vec![
                id_of(1000, "ghostship"),
                id_of(5, "tty"),
                id_of(44, "video"),
            ],
        }),
        file: Some(SocketFile {
            owner: id_of(0, "root"),
            group: id_of(998, "podman"),
            mode: 0o660,
        }),
        running: None,
    };
    let said = with_facts(
        REFUSED,
        &facts,
        " (the container list couldn't be read: Error in the hyper legacy client: client error (Connect): Permission denied (os error 13))",
    );
    assert!(
        said.chars().count() > 300,
        "the whole problem is longer than 300"
    );
    assert!(record_container_problem(&db, &id, &key, &said, 200).unwrap());
    let machine = get(&db, &id).unwrap().unwrap();
    let sentence = machine.containers_problem.clone().unwrap();
    assert!(sentence.starts_with(REFUSED) && !sentence.contains("[socket"));
    assert!(sentence.chars().count() <= 300);
    let kept = machine.containers_problem_facts.clone().unwrap();
    assert_eq!(
        ghostship_proto::trouble::facts_from_json(&kept),
        Some(facts)
    );
    // A good read clears both.
    record_containers(&db, &id, &key, &[], 400).unwrap();
    let machine = get(&db, &id).unwrap().unwrap();
    assert_eq!(machine.containers_problem, None);
    assert_eq!(machine.containers_problem_facts, None);
}

#[test]
fn an_address_for_a_machines_apps_is_a_name_or_number_only() {
    for fine in ["192.168.1.20", "nas.lan", "Nas-1.local"] {
        assert!(super::reach_ok(&fine.to_lowercase()), "{fine}");
    }
    for bad in [
        "",
        "http://nas",
        "nas:8080",
        "nas/x",
        "-nas",
        ".nas",
        "na s",
        "nas@evil.com",
    ] {
        assert!(!super::reach_ok(bad), "{bad}");
    }
}

fn hello_with(features: Vec<String>) -> FromGhostship {
    FromGhostship::Hello {
        version: "0.0.4".into(),
        hostname: "box".into(),
        os: "Linux".into(),
        arch: "x86_64".into(),
        allowed: vec!["stats".into()],
        features,
        seat: None,
        details: None,
    }
}

#[test]
fn hello_stores_feature_words() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let message = hello_with(vec!["hostwatch".into(), "units".into()]);
    assert!(hello(&db, &id, &key, &message, 9).unwrap());
    assert_eq!(
        get(&db, &id).unwrap().unwrap().features,
        ["hostwatch", "units"]
    );
}

#[test]
fn hello_without_features_stores_none() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    assert!(hello(&db, &id, &key, &hello_with(vec!["units".into()]), 9).unwrap());
    // An older Ghostship says none: what the newer one said goes.
    assert!(hello(&db, &id, &key, &hello_with(Vec::new()), 10).unwrap());
    assert!(get(&db, &id).unwrap().unwrap().features.is_empty());
}

#[test]
fn hello_feature_words_are_cleaned() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let mut words: Vec<String> = (0..MAX_FEATURES).map(|n| format!("word{n}")).collect();
    words.insert(0, "con,tainers".into());
    assert_eq!(words.len(), MAX_FEATURES + 1);
    assert!(hello(&db, &id, &key, &hello_with(words), 9).unwrap());
    let kept = get(&db, &id).unwrap().unwrap().features;
    assert_eq!(kept.len(), MAX_FEATURES);
    assert_eq!(kept[0], "containers");
    assert!(kept.iter().all(|word| !word.contains(',')));
}

/// The allow set grew from 32 to 64 words (2026-12-13). Only words travel
/// and are stored, so an older Ghostship's hello reads as before, and a
/// list longer than the old 300 characters is kept whole.
#[test]
fn old_ghostship_hello_still_reads() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    // As Ghostship 0.0.2 sent it: no feature words, the first words only.
    let old: FromGhostship = serde_json::from_str(
        r#"{"kind":"hello","version":"0.0.2","hostname":"box","os":"Linux","arch":"x86_64","allowed":["stats","containers","logs"]}"#,
    )
    .unwrap();
    assert!(hello(&db, &id, &key, &old, 9).unwrap());
    let machine = get(&db, &id).unwrap().unwrap();
    assert_eq!(machine.allowed, ["stats", "containers", "logs"]);
    let reach = crate::machines::reach::GhostshipReach::from_machines(&[machine]);
    assert!(reach.allows("containers") && !reach.allows("pods"));
}

#[test]
fn long_allow_list_is_kept_whole() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let mut allowed: Vec<String> = ghostship_proto::ALLOW_WORDS
        .iter()
        .map(|w| (*w).to_string())
        .collect();
    // Words a newer Ghostship may know, up to the most kept: past the old
    // 300 characters.
    let room = MAX_WORDS - allowed.len();
    allowed.extend((0..room).map(|n| format!("later_word_{n:02}")));
    assert!(allowed.join(",").len() > 300);
    let message = FromGhostship::Hello {
        version: "0.0.5".into(),
        hostname: "box".into(),
        os: "Linux".into(),
        arch: "x86_64".into(),
        allowed: allowed.clone(),
        features: Vec::new(),
        seat: None,
        details: None,
    };
    assert!(hello(&db, &id, &key, &message, 9).unwrap());
    let machine = get(&db, &id).unwrap().unwrap();
    assert!(allowed.len() <= MAX_WORDS);
    assert_eq!(machine.allowed, allowed);
    let reach = crate::machines::reach::GhostshipReach::from_machines(&[machine]);
    for word in ghostship_proto::ALLOW_WORDS {
        assert!(reach.allows(word), "{word}");
    }
}

#[test]
fn stored_words_are_never_cut_in_two() {
    let words: Vec<String> = ["stats", "containers", "logs"]
        .iter()
        .map(|w| (*w).to_string())
        .collect();
    assert_eq!(crate::machines::join_words(&words, 16), "stats,containers");
    assert_eq!(crate::machines::join_words(&words, 15), "stats");
    assert_eq!(
        crate::machines::join_words(&words, 100),
        "stats,containers,logs"
    );
}

#[test]
fn a_short_burst_of_traffic_or_heat_shows_in_the_highest() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    for step in 0..60 {
        let busy = step == 30;
        let mut reading = stats(5.0, 200, 50, 40.0);
        reading.network = vec![ghostship_proto::NetworkRate {
            name: "eth0".to_string(),
            receive: if busy { 90_000_000 } else { 1_000 },
            send: 1_000,
            signal: None,
        }];
        reading.temperatures = vec![ghostship_proto::Temperature {
            name: "cpu".to_string(),
            celsius: if busy { 90.0 } else { 40.0 },
        }];
        record_stats(&db, &id, &key, &reading, 100_000 + step * 60).unwrap();
    }
    let top = |pick, of: &dyn Fn(&Reading) -> f64| {
        readings_picked(&db, &id, 0, i64::MAX, 3600, pick)
            .unwrap()
            .iter()
            .map(of)
            .fold(0.0_f64, f64::max)
    };
    let traffic = |r: &Reading| r.network.iter().map(|n| n.receive as f64).sum::<f64>();
    let heat = |r: &Reading| {
        r.temperatures
            .iter()
            .map(|t| f64::from(t.celsius))
            .fold(0.0, f64::max)
    };
    assert!(
        top(Pick::Highest, &traffic) > 80_000_000.0,
        "the burst shows"
    );
    assert!(
        top(Pick::Average, &traffic) < 5_000_000.0,
        "the average smooths it"
    );
    assert!(top(Pick::Highest, &heat) > 85.0, "the heat shows");
    assert!(top(Pick::Average, &heat) < 45.0, "the average smooths it");
}

#[test]
fn the_highest_total_is_a_total_that_happened() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    // Two interfaces peak in different minutes: the whole host never
    // moved more than 10 MB/s plus the other's 1 KB/s.
    for step in 0..60 {
        let mut reading = stats(5.0, 200, 50, 40.0);
        let rate = |name: &str, busy: bool| ghostship_proto::NetworkRate {
            name: name.to_string(),
            receive: if busy { 10_000_000 } else { 1_000 },
            send: 0,
            signal: None,
        };
        reading.network = vec![rate("eth0", step == 10), rate("eth1", step == 40)];
        record_stats(&db, &id, &key, &reading, 100_000 + step * 60).unwrap();
    }
    let picked = readings_picked(&db, &id, 0, i64::MAX, 3600, Pick::Highest).unwrap();
    let top = picked
        .iter()
        .filter_map(|r| r.network_total().map(|(receive, _)| receive))
        .fold(0.0_f64, f64::max);
    assert!(
        (top - 10_001_000.0).abs() < 1.0,
        "a real total, not 20 MB/s: {top}"
    );
    // Each interface keeps its own peak.
    let eth1 = picked
        .iter()
        .flat_map(|r| r.network.iter().filter(|n| n.name == "eth1"))
        .map(|n| n.receive)
        .max();
    assert_eq!(eth1, Some(10_000_000));
}

#[test]
fn an_archived_drive_raises_no_alert_and_is_left_out_of_readings() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let failing = ghostship_proto::Drive {
        device: "/dev/sdb".into(),
        model: "Old".into(),
        passed: Some(false),
        ..Default::default()
    };
    let mut report = stats(10.0, 200, 50, 40.0);
    report.drives = vec![failing.clone()];
    record_stats(&db, &id, &key, &report, 1000).unwrap();
    let raised = |db: &Connection| {
        conditions::list(db, &id)
            .unwrap()
            .iter()
            .any(|condition| condition.kind == "drive")
    };
    assert!(raised(&db), "a failing drive raises an alert");
    assert_eq!(readings(&db, &id, 0).unwrap()[0].drives.len(), 1);
    // Archived: no reading lists it, and the alert clears once it has not
    // been found for the hold time (about 5 minutes).
    drive_notes::set(&db, &id, "/dev/sdb", "Old", "Old shelf", true).unwrap();
    record_stats(&db, &id, &key, &report, 1060).unwrap();
    record_stats(
        &db,
        &id,
        &key,
        &report,
        1060 + conditions::CLEAR_SECONDS + 60,
    )
    .unwrap();
    assert!(!raised(&db), "an archived drive raises nothing");
    assert!(
        readings(&db, &id, 0)
            .unwrap()
            .iter()
            .all(|r| r.drives.is_empty())
    );
    // Brought back: it alerts again and keeps its name.
    drive_notes::set(&db, &id, "/dev/sdb", "Old", "Old shelf", false).unwrap();
    record_stats(&db, &id, &key, &report, 2000).unwrap();
    assert!(raised(&db));
    let notes = drive_notes::all(&db, &id).unwrap();
    assert_eq!(drive_notes::title(&notes, &failing), "Old shelf");
    // No name and not archived: the note goes away.
    drive_notes::set(&db, &id, "/dev/sdb", "Old", "  ", false).unwrap();
    assert!(drive_notes::all(&db, &id).unwrap().is_empty());
}

#[test]
fn graphics_fans_and_batteries_keep_their_highest_and_lowest_on_a_long_chart() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    for step in 0..60 {
        let spike = step == 30;
        let mut reading = stats(5.0, 200, 50, 40.0);
        reading.gpus = vec![ghostship_proto::Gpu {
            name: "Arc".into(),
            temperature: None,
            busy_percent: Some(if spike { 95.0 } else { 5.0 }),
            memory_used: None,
            memory_total: None,
            power_watts: None,
        }];
        reading.fans = vec![ghostship_proto::Fan {
            name: "Case".into(),
            rpm: if spike { 3000 } else { 900 },
        }];
        reading.batteries = vec![ghostship_proto::Battery {
            name: "BAT0".into(),
            percent: if spike { 10.0 } else { 80.0 },
            state: "Discharging".into(),
        }];
        record_stats(&db, &id, &key, &reading, 100_000 + step * 60).unwrap();
    }
    let picked = |pick| readings_picked(&db, &id, 0, i64::MAX, 3600, pick).unwrap();
    let busy = |r: &Reading| r.gpus[0].busy_percent.unwrap();
    assert!(picked(Pick::Highest).iter().map(busy).fold(0.0, f32::max) > 90.0);
    assert!(picked(Pick::Average).iter().map(busy).fold(0.0, f32::max) < 20.0);
    assert_eq!(
        picked(Pick::Highest).iter().map(|r| r.fans[0].rpm).max(),
        Some(3000)
    );
    // A battery's "highest" is its worst case: the lowest charge it had.
    assert!(
        picked(Pick::Highest)
            .iter()
            .any(|r| r.batteries[0].percent < 20.0)
    );
    assert!(
        picked(Pick::Average)
            .iter()
            .all(|r| r.batteries[0].percent > 70.0)
    );
}

#[test]
fn a_named_drive_is_named_in_its_alert() {
    let drive = ghostship_proto::Drive {
        device: "/dev/sdb".into(),
        model: "ST4000DM".into(),
        passed: Some(false),
        ..Default::default()
    };
    let said = |label| drive_trouble_named(&drive, label).unwrap().1;
    assert!(said(Some("Backup Disk")).starts_with("Drive Backup Disk (/dev/sdb, ST4000DM) "));
    assert!(said(None).starts_with("Drive /dev/sdb (ST4000DM) "));
    assert!(said(Some("")).starts_with("Drive /dev/sdb (ST4000DM) "));
}

#[test]
fn attributes_are_kept_an_hour_apart_and_stay_out_of_readings() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let attribute = |raw| ghostship_proto::Attribute {
        id: 5,
        name: "Reallocated_Sector_Ct".into(),
        value: Some(100),
        worst: Some(100),
        threshold: Some(10),
        raw,
        raw_text: None,
        failed: false,
    };
    let report_at = |raw, at| {
        let mut report = stats(10.0, 200, 50, 40.0);
        report.drives = vec![ghostship_proto::Drive {
            device: "/dev/sda".into(),
            model: "WDC".into(),
            attributes: vec![attribute(raw)],
            ..Default::default()
        }];
        record_stats(&db, &id, &key, &report, at).unwrap();
    };
    report_at(1, 100_000);
    // The same hour: the first one stays.
    report_at(2, 100_100);
    // The next hour.
    report_at(3, 100_000 + 3_600);
    let snapshots = drive_attributes::history(&db, &id, "/dev/sda", "WDC", 0).unwrap();
    assert_eq!(snapshots.len(), 2);
    assert_eq!(snapshots[0].1[0].raw, 1);
    assert_eq!(snapshots[1].1[0].raw, 3);
    // A reading keeps only the rows that are failed or to watch (so a
    // drive's verdict can name its reason), never the whole table.
    assert!(
        readings(&db, &id, 0).unwrap().iter().all(|r| r
            .drives
            .iter()
            .flat_map(|d| &d.attributes)
            .all(|row| matches!(
                drive_attributes::status(row),
                drive_attributes::Status::Failed | drive_attributes::Status::Watch
            ))),
        "a reading carries no healthy attribute rows"
    );
    // Old snapshots are dropped.
    drive_attributes::tidy(&db, 100_000 + 3_600).unwrap();
    assert_eq!(
        drive_attributes::history(&db, &id, "/dev/sda", "WDC", 0)
            .unwrap()
            .len(),
        1
    );
}

/// A reading from a host whose drive file is in this state.
fn drives_report(state: FileState, drives: Vec<Drive>) -> Stats {
    Stats {
        drives,
        drives_read: Some(DrivesRead { state, left_out: 0 }),
        ..stats(10.0, 200, 50, 40.0)
    }
}

/// The drive conditions of a machine: (subject, level).
fn drive_conditions(db: &Connection, id: &str) -> Vec<(String, conditions::Level)> {
    conditions::list(db, id)
        .unwrap()
        .into_iter()
        .filter(|condition| condition.kind == "drive")
        .map(|condition| (condition.subject, condition.level))
        .collect()
}

#[test]
fn drives_stay_as_last_read_while_their_reader_is_silent() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let row = ghostship_proto::Attribute {
        name: "grown_defects".into(),
        raw: 3,
        ..Default::default()
    };
    let failing = Drive {
        device: "/dev/sdb".into(),
        model: "Old".into(),
        passed: Some(false),
        temperature: Some(40.0),
        age: Some(100),
        attributes: vec![row],
        ..Default::default()
    };
    let card = Drive {
        device: "/dev/mmcblk0".into(),
        wear_percent: Some(20),
        ..Default::default()
    };
    let at = 1_000_000;
    let good = drives_report(FileState::Read, vec![failing.clone(), card.clone()]);
    record_stats(&db, &id, &key, &good, at).unwrap();
    // The file goes stale: only the eMMC is in the report, and nothing the
    // SMART drives said is lost, round after round.
    for (after, state) in [(60, FileState::Stale), (7_200, FileState::Missing)] {
        let bad = drives_report(state, vec![card.clone()]);
        record_stats(&db, &id, &key, &bad, at + after).unwrap();
        let latest = latest(&db, &id).unwrap().unwrap();
        assert_eq!(latest.drives_read.unwrap().state, state);
        assert_eq!(latest.drives.len(), 2);
        assert_eq!(latest.drives[0], card);
        let kept = &latest.drives[1];
        assert_eq!(kept.passed, Some(false));
        assert_eq!(kept.age, Some(100 + after as u64));
        assert_eq!(kept.temperature, None, "a temperature nobody measured");
        assert_eq!(kept.attributes, failing.attributes);
    }
    assert!(
        drive_conditions(&db, &id).contains(&("/dev/sdb".into(), conditions::Level::Critical)),
        "its alert stays"
    );
    // Only the table that was read is in its history.
    assert_eq!(
        drive_attributes::history(&db, &id, "/dev/sdb", "Old", 0)
            .unwrap()
            .len(),
        1
    );
    // No longer allowed: gone, as before.
    let off = stats(10.0, 200, 50, 40.0);
    record_stats(&db, &id, &key, &off, at + 7_300).unwrap();
    assert!(latest(&db, &id).unwrap().unwrap().drives.is_empty());
    assert!(drive_conditions(&db, &id).is_empty());
}

#[test]
fn a_drive_reader_that_stopped_is_told_after_a_while_and_cleared_when_it_works() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let said = |at, state| {
        record_stats(&db, &id, &key, &drives_report(state, Vec::new()), at).unwrap();
        !drive_conditions(&db, &id).is_empty()
    };
    let start = 1_000_000;
    assert!(!said(start, FileState::Read));
    // Failing, but not for long enough (a host just started).
    let mut at = start;
    while at < start + READER_FAILED_SECONDS {
        at += 600;
        assert!(!said(at, FileState::Stale), "told after {}", at - start);
    }
    at += 1_200;
    assert!(said(at, FileState::Stale));
    assert_eq!(
        drive_conditions(&db, &id),
        [(
            conditions::DRIVE_READER.to_string(),
            conditions::Level::Warning
        )]
    );
    // The host was off for a day: still told, not "fixed" in between.
    at += 86_400;
    assert!(said(at, FileState::Stale));
    assert!(said(
        at + conditions::CLEAR_SECONDS + 60,
        FileState::Missing
    ));
    at += 3_600;
    // It works again: cleared once that has lasted.
    said(at, FileState::Read);
    assert!(!said(at + conditions::CLEAR_SECONDS + 60, FileState::Read));
    let words: Vec<String> = db
        .prepare("SELECT subject FROM event_outbox ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert!(
        words
            .iter()
            .any(|said| said.contains("SMART timer has stopped writing its file")),
        "{words:?}"
    );
    assert!(
        words
            .iter()
            .any(|said| said == "Box: drive health is being read again"),
        "{words:?}"
    );
}

#[test]
fn a_sas_drive_with_a_growing_count_warns_and_its_failing_count_is_critical() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let said = |at, defects| {
        let counter = |name: &str, raw| ghostship_proto::Attribute {
            name: name.into(),
            raw,
            ..Default::default()
        };
        let drive = Drive {
            device: "/dev/sdc".into(),
            model: "ST8000".into(),
            passed: Some(true),
            attributes: vec![
                counter("grown_defects", defects),
                counter("read_corrected", 1_000 + defects),
            ],
            ..Default::default()
        };
        let report = drives_report(FileState::Read, vec![drive]);
        record_stats(&db, &id, &key, &report, at).unwrap();
        conditions::list(&db, &id)
            .unwrap()
            .into_iter()
            .find(|condition| condition.kind == "drive")
            .map(|condition| (condition.level, condition.detail))
    };
    let at = 1_000_000;
    // A steady count is shown as one to watch, never alerted.
    assert_eq!(said(at, 3), None);
    let stored = latest(&db, &id).unwrap().unwrap().drives.remove(0);
    assert_eq!(drives::verdict(&stored), drives::Verdict::Watch);
    assert_eq!(said(at + 3_600, 3), None);
    let (level, detail) = said(at + 7_200, 5).unwrap();
    assert_eq!(level, conditions::Level::Warning);
    assert!(
        detail.contains("Grown defects went from 3 to 5"),
        "{detail}"
    );
    let (level, detail) = said(at + 10_800, 41).unwrap();
    assert_eq!(level, conditions::Level::Critical);
    assert!(detail.contains("Grown defects: 41"), "{detail}");
}

#[test]
fn a_drives_facts_say_only_what_it_told() {
    assert!(words::drive_facts(&Drive::default()).is_empty());
    let disk = Drive {
        firmware: Some("82.00A82".into()),
        rotation: Some(5400),
        form_factor: Some("3.5 inches".into()),
        protocol: Some("ATA".into()),
        link: Some("3.0 Gb/s".into()),
        link_most: Some("6.0 Gb/s".into()),
        ..Default::default()
    };
    assert_eq!(
        words::drive_facts(&disk).join(", "),
        "Firmware 82.00A82, 5400 rpm, 3.5 inches, SATA at 3.0 Gb/s (it can do 6.0 Gb/s)"
    );
    let full_speed = Drive {
        link: Some("6.0 Gb/s".into()),
        rotation: Some(0),
        ..disk
    };
    assert_eq!(
        words::drive_facts(&full_speed).join(", "),
        "Firmware 82.00A82, Solid state, 3.5 inches, SATA at 6.0 Gb/s"
    );
    let flash = Drive {
        protocol: Some("NVMe".into()),
        ..Default::default()
    };
    assert_eq!(words::drive_facts(&flash), ["Solid state", "NVMe"]);
}

/// The words for a drive's worst attribute.
fn worst_reason(drive: &ghostship_proto::Drive) -> Option<String> {
    drive_attributes::worst(&drive.attributes).map(|(row, _)| words::attribute_reason(row))
}

#[test]
fn a_failed_attribute_makes_the_drive_failing_with_a_named_alert() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let row = |id, name: &str, value, threshold, raw| ghostship_proto::Attribute {
        id,
        name: name.into(),
        value: Some(value),
        worst: Some(value),
        threshold: Some(threshold),
        raw,
        raw_text: None,
        failed: false,
    };
    let mut report = stats(10.0, 200, 50, 40.0);
    report.drives = vec![ghostship_proto::Drive {
        device: "/dev/sdb".into(),
        model: "ST4000".into(),
        passed: Some(true),
        attributes: vec![
            row(9, "Power_On_Hours", 90, 0, 40_000),
            row(5, "Reallocated_Sector_Ct", 100, 10, 8),
            row(187, "Reported_Uncorrect", 5, 10, 14),
        ],
        ..Default::default()
    }];
    record_stats(&db, &id, &key, &report, 1000).unwrap();
    // The reading keeps only the failed and watched rows, and the verdict uses them.
    let stored = &readings(&db, &id, 0).unwrap()[0].drives[0];
    assert_eq!(stored.attributes.len(), 2);
    assert_eq!(drives::verdict(stored), drives::Verdict::Failing);
    assert_eq!(
        worst_reason(stored).as_deref(),
        Some("Reported uncorrectable errors: 14")
    );
    // A critical alert names it.
    let found = conditions::list(&db, &id).unwrap();
    let alert = found.iter().find(|c| c.kind == "drive").unwrap();
    assert!(
        alert.detail.contains("Reported uncorrectable errors: 14"),
        "{alert:?}"
    );
}

#[test]
fn an_attribute_to_watch_marks_the_drive_watch_without_an_alert() {
    let drive = ghostship_proto::Drive {
        device: "/dev/sdb".into(),
        passed: Some(true),
        attributes: vec![ghostship_proto::Attribute {
            id: 199,
            name: "UDMA_CRC_Error_Count".into(),
            raw: 3,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(drives::verdict(&drive), drives::Verdict::Watch);
    assert_eq!(
        worst_reason(&drive).as_deref(),
        Some("Interface CRC errors: 3")
    );
    assert!(drive_trouble(&drive).is_none());
}

#[test]
fn a_critical_count_that_grows_over_a_day_warns_and_a_steady_one_does_not() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    let report_at = |raw, at| {
        let mut report = stats(10.0, 200, 50, 40.0);
        report.drives = vec![ghostship_proto::Drive {
            device: "/dev/sdb".into(),
            model: "ST4000".into(),
            passed: Some(true),
            attributes: vec![ghostship_proto::Attribute {
                id: 199,
                name: "UDMA_CRC_Error_Count".into(),
                raw,
                ..Default::default()
            }],
            ..Default::default()
        }];
        record_stats(&db, &id, &key, &report, at).unwrap();
    };
    let warned = || {
        conditions::list(&db, &id)
            .unwrap()
            .iter()
            .any(|c| c.kind == "drive" && c.detail.contains("getting worse"))
    };
    // A steady count, even above 0, is no warning.
    report_at(3, 100_000);
    report_at(3, 100_000 + 3_600);
    assert!(!warned());
    // Up 3 to 5 within the day: a warning that names it.
    report_at(5, 100_000 + 7_200);
    assert!(warned());
    let found = conditions::list(&db, &id).unwrap();
    let alert = found.iter().find(|c| c.kind == "drive").unwrap();
    assert!(
        alert
            .detail
            .contains("Interface CRC errors went from 3 to 5"),
        "{alert:?}"
    );
}

#[test]
fn a_drives_own_limit_quiets_its_alert_until_the_count_passes_it() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    db.execute(
        "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at)
         VALUES (7, 'morgan', 'morgan', 'x', 'admin', 0)",
        [],
    )
    .unwrap();
    let drive_at = |waiting, hours| ghostship_proto::Drive {
        device: "/dev/sdb".into(),
        model: "ST4000".into(),
        passed: Some(true),
        power_on_hours: Some(hours),
        pending: Some(waiting),
        attributes: vec![ghostship_proto::Attribute {
            id: 197,
            name: "Current_Pending_Sector".into(),
            raw: waiting,
            ..Default::default()
        }],
        ..Default::default()
    };
    let start = 1_000_000;
    // An hour a step, so each report also keeps a snapshot.
    let report = |step: i64, waiting| {
        let mut said = stats(10.0, 200, 50, 40.0);
        said.drives = vec![drive_at(waiting, 500 + step.unsigned_abs())];
        record_stats(&db, &id, &key, &said, start + step * 3600).unwrap();
    };
    let alert = || {
        conditions::list(&db, &id)
            .unwrap()
            .into_iter()
            .find(|condition| condition.kind == "drive")
            .map(|condition| condition.detail)
    };
    report(0, 2);
    assert!(alert().is_some(), "two sectors it can't read");
    // Refused: below the count, without a reason, or for another reading.
    let sectors = drive_limits::Key {
        id: 197,
        name: String::new(),
    };
    let set = |key: &drive_limits::Key, most, reason: &str| {
        let latest = latest(&db, &id).unwrap().unwrap().drives.remove(0);
        drive_limits::set(&db, &id, &latest, key, most, reason, 7, start).unwrap()
    };
    assert_eq!(
        set(&sectors, 1, "Old"),
        Err(drive_limits::Refused::TooLow(2))
    );
    assert_eq!(
        set(&sectors, 3, " \n"),
        Err(drive_limits::Refused::NoReason)
    );
    let hours = drive_limits::Key {
        id: 9,
        name: String::new(),
    };
    assert_eq!(
        set(&hours, 3, "Old"),
        Err(drive_limits::Refused::NothingToWatch)
    );
    assert_eq!(set(&sectors, 3, " Since the move "), Ok(()));
    let kept = drive_limits::all(&db, &id).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].reason, "Since the move");
    assert_eq!(kept[0].set_by.as_deref(), Some("morgan"));
    // Within it, one more included: the alert clears and stays away.
    report(1, 2);
    report(2, 3);
    report(3, 3);
    assert_eq!(alert(), None);
    // Past it: told again.
    report(4, 4);
    assert!(alert().is_some());
    // Taken away: judged as before.
    assert!(drive_limits::remove(&db, &id, "/dev/sdb", "ST4000", &sectors).unwrap());
    assert!(!drive_limits::remove(&db, &id, "/dev/sdb", "ST4000", &sectors).unwrap());
    report(5, 2);
    assert!(alert().is_some());
}

#[test]
fn passing_a_limit_warns_even_for_a_count_that_is_only_shown_without_one() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    db.execute(
        "INSERT INTO machine_drive_limits (machine_id, device, model, attribute_id, name, most,
                                           count_then, hours_then, reason, set_at)
         VALUES (?1, '/dev/sdb', 'ST4000', 5, '', 8, 8, 500, 'Known', 1000000)",
        [&id],
    )
    .unwrap();
    let mut said = stats(10.0, 200, 50, 40.0);
    said.drives = vec![ghostship_proto::Drive {
        device: "/dev/sdb".into(),
        model: "ST4000".into(),
        passed: Some(true),
        power_on_hours: Some(501),
        reallocated: Some(9),
        ..Default::default()
    }];
    record_stats(&db, &id, &key, &said, 1_003_600).unwrap();
    let found = conditions::list(&db, &id).unwrap();
    let alert = found.iter().find(|c| c.kind == "drive").unwrap();
    assert!(
        alert
            .detail
            .contains("Reallocated sectors: 9, and the limit is 8"),
        "{alert:?}"
    );
}

#[test]
fn a_hello_stores_what_kind_of_machine_it_is_and_an_older_one_leaves_it() {
    let db = db();
    let (id, key) = paired_machine(&db, "Box");
    assert_eq!(host_details::of(&db, &id).unwrap(), Default::default());
    let mut said = hello_with(Vec::new());
    if let FromGhostship::Hello { details, .. } = &mut said {
        *details = Some(ghostship_proto::HostDetails {
            os_name: "Debian GNU/Linux 13".into(),
            cpu_model: "AMD Ryzen 7".into(),
            sockets: 1,
            threads: 16,
        });
    }
    assert!(hello(&db, &id, &key, &said, 9).unwrap());
    let kept = host_details::of(&db, &id).unwrap();
    assert_eq!(kept.cpu_model, "AMD Ryzen 7");
    assert_eq!(kept.threads, 16);
    // An older Ghostship says nothing: what is known stays.
    assert!(hello(&db, &id, &key, &hello_with(Vec::new()), 10).unwrap());
    assert_eq!(host_details::of(&db, &id).unwrap(), kept);
}

#[test]
fn the_map_counts_repeats_and_never_the_hosts_own_address() {
    use ghostship_proto::{SecurityEvent, SecurityKind, SecurityRepeat, SecurityReport};
    let db = db();
    let (machine, _) = add(&db, "Server", 1).unwrap().unwrap();
    db.execute(
        "UPDATE machines SET ghostship_key = zeroblob(32), allowed = 'suricata',
             own_addresses = '198.51.100.20' WHERE id = ?1",
        [&machine],
    )
    .unwrap();
    // The host has a public address, and this went out from it.
    let outbound = SecurityReport {
        events: vec![SecurityEvent {
            kind: SecurityKind::Alert,
            at: 50,
            signature_id: 7,
            signature: "ET test".into(),
            category: String::new(),
            severity: 1,
            proto: "TCP".into(),
            src_ip: "198.51.100.20".into(),
            src_port: None,
            dest_ip: "203.0.113.5".into(),
            dest_port: None,
            in_iface: "eth0".into(),
        }],
        ..SecurityReport::default()
    };
    let remote: std::net::IpAddr = "203.0.113.5".parse().unwrap();
    let found = attacks(&db, &machine, &outbound).unwrap();
    assert_eq!(found[0].ends, vec![remote]);
    assert!(record_security(&db, &machine, &[0u8; KEY_LEN], &outbound, 100).unwrap());
    let again = SecurityReport {
        repeats: vec![SecurityRepeat {
            kind: SecurityKind::Alert,
            signature_id: 7,
            signature: "ET test".into(),
            severity: 1,
            src_ip: "198.51.100.20".into(),
            times: 41,
        }],
        ..SecurityReport::default()
    };
    let found = attacks(&db, &machine, &again).unwrap();
    assert_eq!(
        found,
        vec![Attack {
            ends: vec![remote],
            what: "ET test".into(),
            times: 41,
        }]
    );
}

/// A paired machine, what its alerts said, and an away summary of items.
mod away_told {
    use super::*;
    use ghostship_proto::conditions::{Level, Trouble};
    use ghostship_proto::{AwayItem, AwayKind, AwaySummary, AwayUpdate, UpdateOutcome};

    const KEY: [u8; KEY_LEN] = [0; KEY_LEN];

    fn paired() -> (Connection, String) {
        let db = db();
        let (machine, _) = add(&db, "Media server", 1).unwrap().unwrap();
        db.execute(
            "UPDATE machines SET ghostship_key = zeroblob(32) WHERE id = ?1",
            [&machine],
        )
        .unwrap();
        (db, machine)
    }

    fn disk(name: &str, percent: f64, worst: Level, still: bool) -> AwayItem {
        AwayItem {
            subject: name.into(),
            kind: AwayKind::Disk { percent },
            worst,
            first_ago: 40,
            last_ago: 0,
            times: 1,
            still,
        }
    }

    fn away(db: &Connection, machine: &str, items: Vec<AwayItem>, now: i64) {
        let summary = AwaySummary {
            id: 1,
            seconds: 30,
            items,
            updates: Vec::new(),
        };
        assert!(record_away(db, machine, &KEY, &summary, now).unwrap());
    }

    /// What a live reading found, told as it happened.
    fn live(db: &Connection, machine: &str, name: &str, level: Level, now: i64) {
        let found = conditions::Found {
            subject: name.into(),
            level,
            detail: words::condition_disk(name, 92.0),
        };
        conditions::apply(
            db,
            machine,
            "Media server",
            conditions::Kind::Disk,
            &[found],
            None,
            now,
        )
        .unwrap();
    }

    fn alerts(db: &Connection) -> Vec<String> {
        let mut statement = db
            .prepare("SELECT subject FROM event_outbox ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// A disk, a sensor and a container in trouble, from reports as a
    /// Ghostship sends them. The names are longer than what is kept, so the
    /// two paths must cut them alike.
    fn read_live(db: &Connection, machine: &str, from: i64) {
        for step in 0..6 {
            let mut reading = stats(10.0, 200, 92, 82.0);
            reading.disks[0].name = "d".repeat(70);
            reading.temperatures[0].name = "s".repeat(70);
            record_stats(db, machine, &KEY, &reading, from + step * 60).unwrap();
        }
        let restarting = Container {
            oom_killed: false,
            pod: None,
            protected: false,
            labels: Vec::new(),
            name: "c".repeat(120),
            image: "img".into(),
            state: "restarting".into(),
            status: "Restarting (1)".into(),
            health: None,
            ports: Vec::new(),
        };
        assert!(record_containers(db, machine, &KEY, &[restarting], from + 300).unwrap());
    }

    /// The same three, as the away summary says them.
    fn three_while_away() -> Vec<AwayItem> {
        let sensor = AwayItem {
            kind: AwayKind::Temperature { celsius: 82.0 },
            ..disk(&"s".repeat(70), 0.0, Level::Warning, true)
        };
        let container = AwayItem {
            kind: AwayKind::Container {
                trouble: Trouble::Restarting,
            },
            ..disk(&"c".repeat(120), 0.0, Level::Warning, true)
        };
        let full = disk(&"d".repeat(70), 92.0, Level::Warning, true);
        vec![full, sensor, container]
    }

    #[test]
    fn what_live_reports_told_is_known_to_the_away_summary() {
        let (db, machine) = paired();
        read_live(&db, &machine, 100);
        assert_eq!(alerts(&db).len(), 3);
        away(&db, &machine, three_while_away(), 9000);
        assert_eq!(alerts(&db).len(), 3);
        assert_eq!(conditions::list(&db, &machine).unwrap().len(), 3);
    }

    #[test]
    fn what_the_away_summary_told_is_known_to_live_reports() {
        let (db, machine) = paired();
        away(&db, &machine, three_while_away(), 9000);
        assert_eq!(alerts(&db).len(), 1);
        read_live(&db, &machine, 9002);
        assert_eq!(alerts(&db).len(), 1);
        assert_eq!(conditions::list(&db, &machine).unwrap().len(), 3);
    }

    #[test]
    fn a_warning_already_told_is_not_told_again() {
        let (db, machine) = paired();
        live(&db, &machine, "tank", Level::Warning, 100);
        away(
            &db,
            &machine,
            vec![disk("tank", 92.0, Level::Warning, true)],
            9000,
        );
        // Nor when it came and went as the host saw it.
        away(
            &db,
            &machine,
            vec![disk("tank", 92.0, Level::Warning, false)],
            9500,
        );
        assert_eq!(alerts(&db).len(), 1, "only the live one");
        // The activity log still has the whole time.
        let logged: i64 = db
            .query_row(
                "SELECT count(*) FROM activity WHERE after LIKE '%Disk tank reached 92 % full%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(logged >= 1);
    }

    #[test]
    fn one_that_got_worse_is_told_once() {
        let (db, machine) = paired();
        live(&db, &machine, "tank", Level::Warning, 100);
        let critical = disk("tank", 97.0, Level::Critical, true);
        away(&db, &machine, vec![critical.clone()], 9000);
        let said = alerts(&db);
        assert_eq!(said.len(), 2);
        assert!(
            said[1].contains("Disk tank reached 97 % full (critical), still so"),
            "{}",
            said[1]
        );
        // Neither the next reading nor the next summary says it again.
        live(&db, &machine, "tank", Level::Critical, 9002);
        away(&db, &machine, vec![critical], 9500);
        assert_eq!(alerts(&db).len(), 2);
        // A critical one seen as a warning later is no news.
        away(
            &db,
            &machine,
            vec![disk("tank", 92.0, Level::Warning, true)],
            9900,
        );
        assert_eq!(alerts(&db).len(), 2);
    }

    #[test]
    fn a_new_one_is_told_once_and_not_again_by_the_next_reading() {
        let (db, machine) = paired();
        away(
            &db,
            &machine,
            vec![disk("tank", 92.0, Level::Warning, true)],
            9000,
        );
        assert_eq!(alerts(&db).len(), 1);
        live(&db, &machine, "tank", Level::Warning, 9002);
        assert_eq!(alerts(&db).len(), 1);
        let kept = conditions::list(&db, &machine).unwrap();
        assert_eq!((kept.len(), kept[0].first_seen), (1, 8960));
    }

    #[test]
    fn one_that_began_and_ended_while_away_is_told_only_if_critical() {
        let (db, machine) = paired();
        let over = |percent, level| vec![disk("tank", percent, level, false)];
        away(&db, &machine, over(92.0, Level::Warning), 9000);
        assert!(alerts(&db).is_empty());
        away(&db, &machine, over(97.0, Level::Critical), 9500);
        let said = alerts(&db);
        assert_eq!(said.len(), 1);
        assert!(!said[0].contains("still so"), "{}", said[0]);
        assert!(conditions::list(&db, &machine).unwrap().is_empty());
    }

    #[test]
    fn the_alert_names_only_what_is_news() {
        let (db, machine) = paired();
        live(&db, &machine, "tank", Level::Warning, 100);
        away(
            &db,
            &machine,
            vec![
                disk("tank", 92.0, Level::Warning, true),
                disk("spare", 93.0, Level::Warning, true),
            ],
            9000,
        );
        let said = alerts(&db);
        assert_eq!(said.len(), 2);
        assert!(
            said[1].contains("spare") && !said[1].contains("tank"),
            "{}",
            said[1]
        );
    }

    #[test]
    fn a_container_already_told_is_not_told_again() {
        let (db, machine) = paired();
        let restarting = AwayItem {
            subject: "sonarr".into(),
            kind: AwayKind::Container {
                trouble: Trouble::Restarting,
            },
            ..disk("sonarr", 0.0, Level::Warning, true)
        };
        away(&db, &machine, vec![restarting.clone()], 9000);
        away(&db, &machine, vec![restarting], 9500);
        assert_eq!(alerts(&db).len(), 1);
    }

    #[test]
    fn a_disk_under_the_machines_own_limit_is_not_told() {
        let (db, machine) = paired();
        db.execute(
            "INSERT INTO machine_limits (machine_id, kind, warning, critical, minutes)
             VALUES (?1, 'disk', 95, 99, 0)",
            [&machine],
        )
        .unwrap();
        away(
            &db,
            &machine,
            vec![disk("tank", 92.0, Level::Warning, true)],
            9000,
        );
        assert!(alerts(&db).is_empty());
        assert!(conditions::list(&db, &machine).unwrap().is_empty());
    }

    #[test]
    fn an_update_put_back_is_told_beside_an_old_warning() {
        let (db, machine) = paired();
        live(&db, &machine, "tank", Level::Warning, 100);
        let summary = AwaySummary {
            id: 2,
            seconds: 30,
            items: vec![disk("tank", 92.0, Level::Warning, true)],
            updates: vec![AwayUpdate {
                container: "sonarr".into(),
                outcome: UpdateOutcome::PutBack,
                message: String::new(),
                request: None,
            }],
        };
        assert!(record_away(&db, &machine, &KEY, &summary, 9000).unwrap());
        let said = alerts(&db);
        assert_eq!(said.len(), 2);
        assert!(
            said[1].contains("sonarr") && !said[1].contains("tank"),
            "{}",
            said[1]
        );
    }
}
