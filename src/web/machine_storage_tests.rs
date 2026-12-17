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
        "/machines/storage?id=machine-0001&part=volumes"
    );
}

#[test]
fn the_nav_marks_the_current_part() {
    let nav = engine_nav("machine-0001", Part::Networks).into_string();
    assert!(
        nav.contains("part=networks\" aria-current=\"page\""),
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
fn short_ids_drop_the_hash_name() {
    assert_eq!(short_id("sha256:0123456789abcdef"), "0123456789ab");
    assert_eq!(short_id("abc"), "abc");
}

#[test]
fn anonymous_volumes_are_told_apart() {
    assert!(is_anonymous(&"a1".repeat(32)));
    assert!(!is_anonymous("media"));
}
