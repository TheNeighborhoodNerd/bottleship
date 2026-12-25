#![allow(clippy::unwrap_used)]
use super::*;

fn volume(n: usize) -> VolumeUse {
    VolumeUse {
        name: format!("{n}-{}", "v".repeat(400)),
        driver: "local".to_owned(),
        mountpoint: format!("/var/lib/containers/storage/volumes/{n}/_data"),
        size: None,
        created: 0,
        containers: 0,
        project: None,
        kept: Some("named in a quadlet file".to_owned()),
    }
}

#[test]
fn storage_pages_fit_and_cover_every_part() {
    let volumes: Vec<VolumeUse> = (0..300).map(volume).collect();
    let parts = vec![
        StoragePart::Images(Vec::new()),
        StoragePart::Volumes(volumes),
        StoragePart::Networks(Vec::new()),
        StoragePart::Totals(DiskTotals::default()),
    ];
    let pages = pages(9, 5, parts, false);
    assert!(pages.len() > 2);
    let mut kinds = [false; 4];
    let mut volumes_seen = 0;
    for page in &pages {
        assert!(page_len(page) <= PAGE_BUDGET);
        assert_eq!(page.pages as usize, pages.len());
        match &page.part {
            StoragePart::Images(_) => kinds[0] = true,
            StoragePart::Volumes(found) => {
                kinds[1] = true;
                volumes_seen += found.len();
            }
            StoragePart::Networks(_) => kinds[2] = true,
            StoragePart::Totals(_) => kinds[3] = true,
            StoragePart::Containers(_) => {}
        }
    }
    assert_eq!(kinds, [true; 4]);
    assert_eq!(volumes_seen, 300);
    assert!(!pages[0].truncated);
}

#[test]
fn volumes_need_their_own_word() {
    assert_eq!(PruneWhat::UnusedVolumes.word(), "prune_volumes");
    assert_eq!(
        PruneWhat::Volume {
            name: "data".to_owned()
        }
        .word(),
        "prune_volumes"
    );
    assert_eq!(
        PruneWhat::UnusedImages {
            untagged_only: true
        }
        .word(),
        "prune"
    );
    assert_eq!(
        PruneWhat::Network {
            name: "web".to_owned()
        }
        .word(),
        "prune"
    );
}

#[test]
fn requests_refuse_unknown_fields() {
    assert!(serde_json::from_str::<StorageRequest>(r#"{"id":1,"at":2,"x":3}"#).is_err());
    let ok: PruneRequest =
        serde_json::from_str(r#"{"id":1,"at":2,"what":"UnusedNetworks"}"#).unwrap();
    assert_eq!(ok.what, PruneWhat::UnusedNetworks);
}

#[test]
fn a_network_row_from_an_older_ghostship_still_reads() {
    let old = r#"{"name":"web","driver":"bridge","scope":"local","subnets":["10.0.0.0/24"],"containers":2,"kept":null}"#;
    let row: NetworkUse = serde_json::from_str(old).unwrap();
    assert!(row.gateways.is_empty());
    assert_eq!(row.attachable, None);
    assert!(row.ipam_driver.is_empty());
    // Nothing new is sent when there is nothing to say, so an older Bottleship
    // sees the same row as before.
    let again = serde_json::to_string(&row).unwrap();
    assert!(!again.contains("gateways") && !again.contains("attachable"));
    assert!(!again.contains("ipam_driver"));
    // And the new figures survive a round trip.
    let new = NetworkUse {
        gateways: vec!["10.0.0.1".into()],
        attachable: Some(true),
        ipam_driver: "default".into(),
        ..row
    };
    let back: NetworkUse = serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
    assert_eq!(back, new);
}
