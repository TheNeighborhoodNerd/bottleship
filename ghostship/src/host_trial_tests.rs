#![allow(clippy::unwrap_used)]
use super::*;
use crate::bus::made::all;

fn ask() -> CardAsk {
    CardAsk {
        card: "enp3s0".into(),
        automatic: false,
        address: "192.0.2.20".into(),
        prefix: 24,
        router: "192.0.2.1".into(),
        name_servers: vec!["192.0.2.1".into()],
    }
}

fn profile(method: &str) -> Profile {
    HashMap::from([
        (
            "connection".to_string(),
            all(vec![("id", Variant::from("Wired"))]),
        ),
        (
            "ipv4".to_string(),
            all(vec![
                ("method", Variant::from(method.to_string())),
                ("dns-data", Variant::from(vec!["198.51.100.1".to_string()])),
                ("may-fail", Variant::from(false)),
            ]),
        ),
    ])
}

#[test]
fn only_the_address_part_of_a_profile_changes() {
    let new = changed(profile("auto"), &ask()).unwrap();
    assert_eq!(bus::text(&new["connection"], "id"), "Wired");
    let four = &new["ipv4"];
    assert_eq!(bus::text(four, "method"), "manual");
    assert_eq!(bus::text(four, "gateway"), "192.0.2.1");
    assert_eq!(bus::get::<bool>(four, "may-fail"), Some(false));
    assert_eq!(bus::get::<bool>(four, "ignore-auto-dns"), Some(true));
    assert!(!four.contains_key("dns-data"));
    assert_eq!(
        bus::list::<u32>(four, "dns"),
        vec![u32::from_ne_bytes([192, 0, 2, 1])]
    );
}

#[test]
fn back_to_the_router_takes_everything_from_it() {
    let mut automatic = ask();
    automatic.automatic = true;
    automatic.name_servers.clear();
    let new = changed(profile("manual"), &automatic).unwrap();
    let four = &new["ipv4"];
    assert_eq!(bus::text(four, "method"), "auto");
    assert!(!four.contains_key("gateway") && !four.contains_key("address-data"));
    assert_eq!(bus::get::<bool>(four, "ignore-auto-dns"), Some(false));
    assert!(changed(profile("shared"), &ask()).is_err());
}
