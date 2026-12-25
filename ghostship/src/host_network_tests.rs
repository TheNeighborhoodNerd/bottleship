#![allow(clippy::unwrap_used)]
use super::*;
use crate::bus::made::{all, object, path};
use zbus::Variant;

#[test]
fn a_card_has_its_addresses_and_how_it_got_them() {
    let mut objects = Objects::new();
    let base = "/org/freedesktop/NetworkManager";
    let card = |name: &str, kind: u32, state: u32| {
        all(vec![
            ("Interface", Variant::from(name.to_string())),
            ("DeviceType", Variant::from(kind)),
            ("State", Variant::from(state)),
            ("Ip4Config", path(&format!("{base}/IP4Config/1"))),
            (
                "ActiveConnection",
                path(&format!("{base}/ActiveConnection/1")),
            ),
        ])
    };
    object(
        &mut objects,
        &format!("{base}/Devices/1"),
        vec![
            (DEVICE, card("enp3s0", 1, 100)),
            (WIRED, all(vec![("Speed", Variant::from(1000_u32))])),
        ],
    );
    object(
        &mut objects,
        &format!("{base}/Devices/2"),
        vec![(DEVICE, card("lo", 32, 100))],
    );
    object(
        &mut objects,
        &format!("{base}/Devices/3"),
        vec![(DEVICE, card("br-0a1b", 13, 100))],
    );
    let address = HashMap::from([
        (
            "address".to_string(),
            Variant::from("192.0.2.20".to_string()),
        ),
        ("prefix".to_string(), Variant::from(24_u32)),
    ]);
    let server = HashMap::from([(
        "address".to_string(),
        Variant::from("192.0.2.1".to_string()),
    )]);
    object(
        &mut objects,
        &format!("{base}/IP4Config/1"),
        vec![(
            IP4,
            all(vec![
                ("AddressData", Variant::from(vec![address])),
                ("NameserverData", Variant::from(vec![server])),
                ("Gateway", Variant::from("192.0.2.1".to_string())),
            ]),
        )],
    );
    object(
        &mut objects,
        &format!("{base}/ActiveConnection/1"),
        vec![(ACTIVE, all(vec![("Connection", path("/settings/1"))]))],
    );
    let methods = HashMap::from([("/settings/1".to_string(), "manual".to_string())]);
    let sheet = sheet(&objects, &methods);
    assert_eq!(sheet.cards.len(), 2, "loopback isn't a card");
    let first = &sheet.cards[0];
    assert_eq!((first.name.as_str(), first.speed), ("enp3s0", 1000));
    assert_eq!(first.kind, CardKind::Cable);
    assert_eq!(first.state, CardState::Connected);
    assert_eq!(first.addresses, vec!["192.0.2.20/24"]);
    assert_eq!(first.name_servers, vec!["192.0.2.1"]);
    assert_eq!(first.router, "192.0.2.1");
    assert_eq!(first.automatic, Some(false));
    assert_eq!(sheet.cards[1].kind, CardKind::Containers);
}
