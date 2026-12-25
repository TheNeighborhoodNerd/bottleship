#![allow(clippy::unwrap_used, clippy::panic)]

use super::*;

#[test]
fn the_network_form_is_read() {
    let made = made_from(&FormAnswers::parse(
        "kind=network&name=lan&driver=macvlan&parent=eth0&subnet=192.0.2.0%2F24&gateway=192.0.2.1&internal=yes",
    ))
    .unwrap();
    let Made::Network(network) = made else {
        panic!("a network")
    };
    assert_eq!(network.driver, NetworkDriver::Macvlan);
    assert_eq!(network.parent, "eth0");
    assert!(network.internal);
    // A bridge never sits on an interface, whatever the form sent.
    let Made::Network(bridge) = made_from(&FormAnswers::parse(
        "kind=network&name=apps&driver=bridge&parent=eth0",
    ))
    .unwrap() else {
        panic!("a network")
    };
    assert!(bridge.parent.is_empty());
    assert!(made_from(&FormAnswers::parse("kind=network&name=x&driver=overlay")).is_err());
}

#[test]
fn the_volume_form_is_read() {
    let Made::Volume(volume) = made_from(&FormAnswers::parse(
        "kind=volume&name=data&options=type%3Dtmpfs%0Ao%3Dsize%3D64m&labels=team%3Dhome",
    ))
    .unwrap() else {
        panic!("a volume")
    };
    assert_eq!(volume.options.len(), 2);
    assert_eq!(
        volume.labels,
        vec![("team".to_string(), "home".to_string())]
    );
    assert!(
        made_from(&FormAnswers::parse(
            "kind=volume&name=data&options=nonsense"
        ))
        .is_err()
    );
}
