use super::*;
use ghostship_proto::storage::Pruned;

#[test]
fn parts_read_from_the_address() {
    assert_eq!(Part::from_key("volumes"), Part::Volumes);
    assert_eq!(Part::from_key("networks"), Part::Networks);
    // Containers lives on the machine's tab; anything else is Images.
    assert_eq!(Part::from_key("containers"), Part::Images);
    assert_eq!(Part::from_key("nonsense"), Part::Images);
    assert_eq!(
        storage_address("machine-0001", Part::Volumes),
        "/containers/storage?id=machine-0001&part=volumes&in=section"
    );
}

#[test]
fn the_nav_marks_the_current_part() {
    let nav = engine_nav("machine-0001", Part::Networks).into_string();
    assert!(
        nav.contains("part=networks&amp;in=section\" aria-current=\"page\""),
        "{nav}"
    );
    assert_eq!(nav.matches("aria-current").count(), 1);
}

#[test]
fn removal_forms_are_checked() {
    assert!(matches!(
        prune_what("untagged", ""),
        Some((
            PruneWhat::UnusedImages {
                untagged_only: true
            },
            Part::Images
        ))
    ));
    assert!(matches!(
        prune_what("volumes", ""),
        Some((PruneWhat::UnusedVolumes, Part::Volumes))
    ));
    assert!(matches!(
        prune_what("volume", " media "),
        Some((PruneWhat::Volume { name }, Part::Volumes)) if name == "media"
    ));
    // One thing needs its name; an unknown word is nothing.
    assert!(prune_what("image", "").is_none());
    assert!(prune_what("network", "a\nb").is_none());
    assert!(prune_what("everything", "").is_none());
}

#[test]
fn the_filter_keeps_unused_and_searched_rows() {
    let filter = Filter {
        search: "jelly".into(),
        unused_only: true,
        paging: (1, 25),
    };
    assert!(filter.keeps(&["jellyfin_config"], 0));
    assert!(!filter.keeps(&["jellyfin_config"], 1));
    assert!(!filter.keeps(&["sonarr"], 0));
}

#[test]
fn the_answer_says_what_went_and_what_stayed() {
    let done = Pruned {
        removed: vec!["a".into(), "b".into(), "c".into()],
        kept: vec![("media".into(), "named in a quadlet file".into())],
        freed: 1_200_000_000,
    };
    let said = prune_said(&done);
    assert!(said.starts_with("Removed 3 and freed "), "{said}");
    assert!(said.contains("media (named in a quadlet file)"), "{said}");
    let nothing = Pruned {
        removed: vec![],
        kept: vec![],
        freed: 0,
    };
    assert_eq!(prune_said(&nothing), words::PRUNE_NOTHING);
}

#[test]
fn a_removal_that_stopped_part_way_still_says_what_went() {
    let done = Pruned {
        removed: vec!["a".into()],
        kept: vec![],
        freed: 1_200_000_000,
    };
    let (ok, said, logged) = prune_outcome("volume", &done, Some(&machines::Answer::NoAnswer));
    assert!(!ok);
    assert!(said.starts_with("Removed 1 and freed "), "{said}");
    assert!(
        said.ends_with(&words::answer(&machines::Answer::NoAnswer).1),
        "{said}"
    );
    assert!(logged.starts_with("removed volume: 1, freed "), "{logged}");
    assert!(logged.contains(words::NO_ANSWER_LOG), "{logged}");
    // Nothing gone yet: only why.
    let none = Pruned {
        removed: vec![],
        kept: vec![],
        freed: 0,
    };
    let (ok, said, logged) = prune_outcome("volume", &none, Some(&machines::Answer::NotConnected));
    assert!(!ok);
    assert_eq!(said, words::NOT_CONNECTED);
    assert_eq!(
        logged,
        words::outcome_log("volume", &machines::Answer::NotConnected)
    );
}

#[test]
fn short_ids_drop_the_hash_name() {
    assert_eq!(short_id("sha256:0123456789abcdef"), "0123456789ab");
    assert_eq!(short_id("abc"), "abc");
}

#[test]
fn anonymous_volumes_are_told_apart() {
    assert!(is_anonymous(&"a1".repeat(32)));
    assert!(!is_anonymous("media"));
}

#[test]
fn several_names_prune_each_one_and_a_whole_kind_once() {
    let names = |count: usize| (0..count).map(|_| "cache");
    let asked = |what, count| prunes(what, names(count)).map(|asks| asks.len());
    for kind in ["image", "volume", "network"] {
        assert_eq!(asked(kind, 3), Some(3), "{kind}");
        assert_eq!(asked(kind, MAX_PICKED + 5), Some(MAX_PICKED), "{kind}");
        // Nothing ticked: nothing is asked of the host.
        assert_eq!(asked(kind, 0), None, "{kind}");
    }
    for kind in ["images", "untagged", "networks", "volumes"] {
        assert_eq!(asked(kind, 0), Some(1), "{kind}");
        assert_eq!(asked(kind, 40), Some(1), "{kind}");
    }
    assert_eq!(asked("everything", 1), None);
}

fn network(name: &str) -> NetworkUse {
    NetworkUse {
        name: name.into(),
        driver: "bridge".into(),
        scope: "local".into(),
        subnets: vec!["10.89.0.0/24".into()],
        containers: 1,
        kept: None,
        gateways: Vec::new(),
        attachable: None,
        ipam_driver: String::new(),
    }
}

fn test_machine() -> Machine {
    Machine {
        id: "machine-nets".into(),
        name: "box".into(),
        paired: true,
        hostname: String::new(),
        version: String::new(),
        os: String::new(),
        arch: String::new(),
        allowed: Vec::new(),
        made_at: 0,
        paired_at: Some(0),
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

fn networks_html(networks: &[NetworkUse]) -> String {
    let filter = Filter {
        search: String::new(),
        unused_only: false,
        paging: (1, 25),
    };
    networks_table(&test_machine(), &filter, networks, false)
        .0
        .into_string()
}

#[test]
fn an_older_ghostship_leaves_the_extra_network_columns_out() {
    // No gateway, attachable or IPAM driver sent: no such columns.
    let html = networks_html(&[network("podman"), network("web")]);
    assert!(html.contains(">Subnets<"), "{html}");
    for column in ["Gateway", "Attachable", "IPAM driver"] {
        assert!(!html.contains(column), "{column}: {html}");
    }
}

#[test]
fn the_network_table_shows_gateway_attachable_and_ipam_driver() {
    let mut media = network("media");
    media.subnets = vec!["10.89.0.0/24".into(), "fd00::/64".into()];
    media.gateways = vec!["10.89.0.1".into(), String::new()];
    media.attachable = Some(true);
    media.ipam_driver = "default".into();
    let mut plain = network("plain");
    plain.attachable = Some(false);
    let html = networks_html(&[media, plain]);
    for shown in [
        ">Gateway<",
        ">Attachable<",
        ">IPAM driver<",
        "<code>10.89.0.1</code>",
        "<td>Yes</td>",
        "<td>No</td>",
        "<td>default</td>",
    ] {
        assert!(html.contains(shown), "{shown}: {html}");
    }
}
