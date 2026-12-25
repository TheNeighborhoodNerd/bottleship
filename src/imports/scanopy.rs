//! Scanopy's hosts (its API's `/api/v1/hosts`) as names for the devices on
//! Network. Only names and addresses are read. A name the admin gave a
//! device here always stays.

use std::collections::HashSet;

use serde_json::Value;

use super::words;
use crate::integrations::devices::mac;
use crate::network::Listed;

/// The biggest file read: a few thousand hosts with their services.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
/// The most names offered at once, so the form stays within a form's limit.
pub const MOST: usize = 150;

/// A host of the file that has a name of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    pub name: String,
    pub macs: Vec<String>,
    pub ips: Vec<String>,
}

/// A name for a device that has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub mac: String,
    /// What the device is called now: the name it reports, if any.
    pub now: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Matched {
    pub names: Vec<Named>,
    /// Devices whose own name here stays.
    pub kept: usize,
    /// Named hosts that are no device on Network.
    pub missing: usize,
    /// More than [`MOST`] were found.
    pub more: bool,
}

/// Every named host of the file, or why it can't be read.
pub fn read(bytes: &[u8]) -> Result<Vec<Host>, &'static str> {
    let file: Value = serde_json::from_slice(bytes).map_err(|_| words::DEVICES_NOT_READ)?;
    let hosts = file
        .as_array()
        .or_else(|| file["data"].as_array())
        .ok_or(words::DEVICES_NOT_READ)?;
    // Another app's list is refused rather than read as "no names".
    if hosts
        .iter()
        .any(|host| !host["ip_addresses"].is_array() || !host["name"].is_string())
    {
        return Err(words::DEVICES_NOT_READ);
    }
    Ok(hosts.iter().filter_map(host).collect())
}

fn host(entry: &Value) -> Option<Host> {
    let name = ["name", "hostname"]
        .into_iter()
        .filter_map(|key| entry[key].as_str())
        .find_map(crate::integrations::devices::plain_name)?
        .chars()
        .take(crate::network::MAX_NAME_CHARS)
        .collect();
    let mut found = Host {
        name,
        macs: Vec::new(),
        ips: Vec::new(),
    };
    for list in ["ip_addresses", "interfaces"] {
        for address in entry[list].as_array().into_iter().flatten() {
            found
                .macs
                .extend(address["mac_address"].as_str().and_then(mac));
            if let Some(ip) = address["ip_address"]
                .as_str()
                .and_then(|text| text.parse::<std::net::IpAddr>().ok())
                .filter(|ip| !ip.is_loopback())
            {
                found.ips.push(ip.to_string());
            }
        }
    }
    Some(found)
}

/// Which devices get which name: by hardware address, else (a host whose
/// hardware address Scanopy never saw) by IP address. A device gets at most
/// one name, the first.
pub fn matched(hosts: &[Host], devices: &[Listed]) -> Matched {
    let mut out = Matched::default();
    let mut used: HashSet<&str> = HashSet::new();
    for host in hosts {
        let device = devices.iter().find(|device| {
            if host.macs.is_empty() {
                device.ips.iter().any(|ip| host.ips.contains(ip))
            } else {
                host.macs.contains(&device.mac)
            }
        });
        let Some(device) = device else {
            out.missing += 1;
            continue;
        };
        if !used.insert(&device.mac) {
            continue;
        }
        if device.name.is_some() {
            out.kept += 1;
        } else if out.names.len() == MOST {
            out.more = true;
        } else {
            out.names.push(Named {
                mac: device.mac.clone(),
                now: device.reported.clone(),
                name: host.name.clone(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn named_hosts_are_read_with_their_addresses() {
        let file = br#"{"success":true,"data":[
            {"name":"Printer","hostname":null,"ip_addresses":[
                {"ip_address":"127.0.0.1","mac_address":null},
                {"ip_address":"10.0.0.9","mac_address":"DA:A8:49:D5:7A:D4"}],"interfaces":[]},
            {"name":"","hostname":"attic","ip_addresses":[{"ip_address":"10.0.0.7","mac_address":null}]},
            {"name":"","hostname":null,"ip_addresses":[{"ip_address":"10.0.0.8","mac_address":null}]}
        ],"meta":{}}"#;
        let hosts = read(file).unwrap();
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].name, "Printer");
        assert_eq!(hosts[0].macs, [mac("DA:A8:49:D5:7A:D4").unwrap()]);
        assert_eq!(hosts[0].ips, ["10.0.0.9"]);
        assert_eq!(hosts[1].name, "attic");
    }

    #[test]
    fn another_file_is_refused() {
        for other in [
            &b"not json"[..],
            br#"{"data":"x"}"#,
            br#"[{"name":"an app","href":"http://x"}]"#,
        ] {
            assert_eq!(read(other), Err(words::DEVICES_NOT_READ));
        }
    }
}
