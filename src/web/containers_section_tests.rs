#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn parts_have_stable_addresses() {
    // Others link here: keep these addresses as they are.
    assert_eq!(
        address(Part::Containers, Some("machine-0001")),
        "/containers?part=containers&host=machine-0001"
    );
    assert_eq!(address(Part::Stacks, None), "/containers?part=stacks");
    for part in Part::ALL {
        assert_eq!(Part::from_key(part.key()), part);
    }
    assert_eq!(Part::from_key("made-up"), Part::Containers);
    assert_eq!(Part::from_key(""), Part::Containers);
}

#[test]
fn host_pages_stay_inside_the_section() {
    assert_eq!(
        inside("/machines/storage?id=a&part=images"),
        "/machines/storage?id=a&part=images&in=section"
    );
    assert_eq!(inside("/machines/logs"), "/machines/logs?in=section");
    for part in Part::ALL {
        if let Some(storage) = part.storage() {
            assert_eq!(Part::from_storage(storage), part);
            assert!(part.one_host());
        }
    }
    assert!(Part::Logs.one_host());
    assert!(!Part::Containers.one_host());
    assert!(!Part::Map.one_host());
}
