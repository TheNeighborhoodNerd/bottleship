//! Which switch port this machine is plugged into (Scanopy port, P5): with
//! `lldp` in the host's own `GHOSTSHIP_ALLOW` (Bottleship can't turn it on),
//! Ghostship asks a local lldpd what it heard, through
//! `lldpcli -f json show neighbors` (fixed arguments, nothing from
//! Bottleship on its command line, five seconds, at most 1 MB read; the same
//! runner as `nvidia-smi`). Ghostship sends no LLDP itself and opens no raw
//! socket: lldpd does the listening. No lldpd, no `lldpcli`, or an answer
//! of a shape this doesn't know gives nothing.
//!
//! In a container, the host's `/run/lldpd.socket` must be mounted in and
//! the socket's group given (`lldpcli` is in Ghostship's image); outside one, Ghostship's user must be in the group
//! that owns the socket (`_lldpd`, or `adm` on Debian and Ubuntu).
//!
//! The reading of lldpcli's JSON follows Scanopy's
//! `daemon/discovery/service/lldpd.rs` (<https://github.com/scanopy/scanopy>,
//! AGPL-3.0-only): `interface` is an object or a list of one-key objects,
//! `chassis` is keyed by the switch's name, and a shape it doesn't know is
//! an error, never an empty list, so a changed lldpd can't wipe what
//! Bottleship knows.

use std::time::Duration;

use ghostship_proto::lldp::{LldpNeighbour, MAX_NEIGHBOURS, checked};
use serde_json::Value;

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_OUTPUT: u64 = 1024 * 1024;
const ARGS: [&str; 4] = ["-f", "json", "show", "neighbors"];

/// lldpd's client in Ghostship's image (ghostship/lldp-files.sh).
const OURS: &str = "/usr/lib/ghostship/lldp/lldpcli";
const LIBRARIES: &str = "/usr/lib/ghostship/lldp/lib";

/// Whether the host allows it.
pub fn allowed(settings: &crate::config::Settings) -> bool {
    settings.allows("lldp")
}

/// What lldpd heard now, or `None` if it couldn't be asked or answered in a
/// shape this doesn't know. Blocks for up to five seconds.
pub fn read() -> Option<Vec<LldpNeighbour>> {
    // The one in Ghostship's image, else the machine's own.
    let tries = [
        (OURS, Some(LIBRARIES)),
        ("/usr/sbin/lldpcli", None),
        ("lldpcli", None),
    ];
    let output =
        tries.into_iter().find_map(|(program, libraries)| {
            match crate::gpus::run_one_with(program, libraries, &ARGS, TIMEOUT, MAX_OUTPUT) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                other => Some(other.ok().flatten()),
            }
        })??;
    parse(&serde_json::from_str(&output).ok()?)
}

/// lldpcli's JSON as neighbours, each checked, at most [`MAX_NEIGHBOURS`].
fn parse(json: &Value) -> Option<Vec<LldpNeighbour>> {
    let lldp = json.get("lldp")?.as_object()?;
    let Some(interfaces) = lldp.get("interface") else {
        // `{"lldp": {}}`: no neighbours. Any other key means it moved.
        return lldp.is_empty().then(Vec::new);
    };
    let entries: Vec<&serde_json::Map<String, Value>> = match interfaces {
        Value::Array(items) => items.iter().filter_map(Value::as_object).collect(),
        Value::Object(map) => vec![map],
        _ => return None,
    };
    let mut out = Vec::new();
    for entry in entries {
        for (interface, body) in entry {
            let remote = body
                .get("chassis")
                .and_then(Value::as_object)
                .and_then(|chassis| chassis.iter().next());
            let switch_mac = remote
                .and_then(|(_, chassis)| id_pair(chassis))
                .filter(|(kind, _)| *kind == "mac")
                .map(|(_, value)| value.to_string());
            let port = body.get("port");
            let found = LldpNeighbour {
                interface: interface.clone(),
                switch: remote.map(|(name, _)| name.clone()),
                switch_mac,
                port: port.and_then(id_pair).map(|(_, value)| value.to_string()),
                // lldpd pads a missing description to " ".
                port_description: port
                    .and_then(|p| p.get("descr"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
            };
            if let Some(found) = checked(&found)
                && out.len() < MAX_NEIGHBOURS
            {
                out.push(found);
            }
        }
    }
    Some(out)
}

fn id_pair(body: &Value) -> Option<(&str, &str)> {
    let id = body.get("id")?;
    Some((id.get("type")?.as_str()?, id.get("value")?.as_str()?))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    /// Scanopy's sample, trimmed from a real `lldpcli -f json show neighbors
    /// details` (lldpcli 1.0.18 reading lldpd 1.0.19).
    const NEIGHBOURS: &str = r#"{
      "lldp": {
        "interface": [
          { "eno1": {
              "via": "LLDP",
              "chassis": { "netlab-leaf2": {
                "id": { "type": "mac", "value": "C0:C9:89:EF:20:D2" },
                "descr": "Arrcus Operating System (ArcOS)",
                "mgmt-ip": "10.22.64.105" } },
              "port": { "id": { "type": "ifname", "value": "swp1" }, "descr": " " } } },
          { "eno3": {
              "via": "LLDP",
              "chassis": { "netlab-mgmt0": {
                "id": { "type": "mac", "value": "dc:da:4d:86:f4:ea" },
                "descr": "SONiC Software Version: 4.0.0",
                "mgmt-ip": ["10.22.64.82", "fe80::1"] } },
              "port": { "id": { "type": "local", "value": "Ethernet2" },
                        "descr": "netlab-server : OS" } } }
        ]
      }
    }"#;

    #[test]
    fn neighbours_from_both_shapes() {
        let found = parse(&serde_json::from_str(NEIGHBOURS).unwrap()).unwrap();
        assert_eq!(
            found,
            vec![
                LldpNeighbour {
                    interface: "eno1".into(),
                    switch: Some("netlab-leaf2".into()),
                    switch_mac: Some("c0:c9:89:ef:20:d2".into()),
                    port: Some("swp1".into()),
                    port_description: None,
                },
                LldpNeighbour {
                    interface: "eno3".into(),
                    switch: Some("netlab-mgmt0".into()),
                    switch_mac: Some("dc:da:4d:86:f4:ea".into()),
                    port: Some("Ethernet2".into()),
                    port_description: Some("netlab-server : OS".into()),
                },
            ]
        );
        // One interface comes as an object, not a list.
        let single = r#"{"lldp":{"interface":{"eth0":{
            "chassis":{"sw":{"id":{"type":"local","value":"x"}}},
            "port":{"id":{"type":"ifname","value":"ge-0/0/1"}}}}}}"#;
        let found = parse(&serde_json::from_str(single).unwrap()).unwrap();
        assert_eq!(found[0].switch_mac, None);
        assert_eq!(found[0].port.as_deref(), Some("ge-0/0/1"));
    }

    /// From two lldpd 1.0.18 (Debian 13) hearing each other in a test lab,
    /// 2026-12-13: one interface as an object, a port id that is an address.
    const LAB: &str = r#"{"lldp":{"interface":{"eth0":{"via":"LLDP","rid":"1","age":"0 day, 00:00:33","chassis":{"lab-switch-b":{"id":{"type":"mac","value":"ae:81:d9:85:16:9a"},"descr":"lab switch b","mgmt-ip":["10.89.77.5","fe80::ac81:d9ff:fe85:169a"],"mgmt-iface":["2","2"],"capability":[{"type":"Bridge","enabled":false},{"type":"Router","enabled":true},{"type":"Wlan","enabled":false},{"type":"Station","enabled":false}]}},"port":{"id":{"type":"mac","value":"ae:81:d9:85:16:9a"},"descr":"eth0","ttl":"120"}}}}}"#;

    #[test]
    fn a_real_lldpd_answer() {
        let found = parse(&serde_json::from_str(LAB).unwrap()).unwrap();
        assert_eq!(
            found,
            vec![LldpNeighbour {
                interface: "eth0".into(),
                switch: Some("lab-switch-b".into()),
                switch_mac: Some("ae:81:d9:85:16:9a".into()),
                port: Some("ae:81:d9:85:16:9a".into()),
                port_description: Some("eth0".into()),
            }]
        );
    }

    #[test]
    fn empty_is_empty_and_an_unknown_shape_is_nothing() {
        for empty in [r#"{"lldp":{}}"#, r#"{"lldp":{"interface":[]}}"#] {
            assert_eq!(
                parse(&serde_json::from_str(empty).unwrap()),
                Some(Vec::new())
            );
        }
        for odd in [
            r#"{"lldp-neighbors":{"interface":[]}}"#,
            r#"{"lldp":{"interfaces":{}}}"#,
            r#"{"lldp":{"interface":"eth0"}}"#,
            r#"{"lldp":[]}"#,
        ] {
            assert_eq!(parse(&serde_json::from_str(odd).unwrap()), None, "{odd}");
        }
    }

    #[test]
    fn no_more_than_the_limit() {
        let many: Vec<String> = (0..40)
            .map(|i| {
                format!(r#"{{"eth{i}":{{"port":{{"id":{{"type":"ifname","value":"p{i}"}}}}}}}}"#)
            })
            .collect();
        let json = format!(r#"{{"lldp":{{"interface":[{}]}}}}"#, many.join(","));
        let found = parse(&serde_json::from_str(&json).unwrap()).unwrap();
        assert_eq!(found.len(), MAX_NEIGHBOURS);
    }
}
