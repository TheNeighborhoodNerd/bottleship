//! Making a volume or a network (C5 Task 10), after the checks in
//! [`ghostship_proto::storage_create::refusal`] are made again here.

use std::collections::HashMap;

use bollard::Docker;
use bollard::models::{Ipam, IpamConfig, NetworkCreateRequest, VolumeCreateRequest};
use ghostship_proto::storage_create::{
    Made, NetworkDriver, NetworkSpec, StorageCreateRequest, VolumeSpec, refusal,
};

fn map(pairs: &[(String, String)]) -> Option<HashMap<String, String>> {
    (!pairs.is_empty()).then(|| pairs.iter().cloned().collect())
}

pub fn volume_body(volume: &VolumeSpec) -> VolumeCreateRequest {
    VolumeCreateRequest {
        name: Some(volume.name.clone()),
        driver: Some("local".to_string()),
        driver_opts: map(&volume.options),
        labels: map(&volume.labels),
        ..VolumeCreateRequest::default()
    }
}

pub fn network_body(network: &NetworkSpec) -> NetworkCreateRequest {
    let ipam = (!network.subnet.is_empty()).then(|| Ipam {
        driver: Some("default".to_string()),
        config: Some(vec![IpamConfig {
            subnet: Some(network.subnet.clone()),
            gateway: (!network.gateway.is_empty()).then(|| network.gateway.clone()),
            ip_range: (!network.ip_range.is_empty()).then(|| network.ip_range.clone()),
            ..IpamConfig::default()
        }]),
        options: None,
    });
    let options = match network.driver {
        NetworkDriver::Bridge => None,
        NetworkDriver::Macvlan | NetworkDriver::Ipvlan => Some(HashMap::from([(
            "parent".to_string(),
            network.parent.clone(),
        )])),
    };
    NetworkCreateRequest {
        name: network.name.clone(),
        driver: Some(network.driver.word().to_string()),
        internal: Some(network.internal),
        ipam,
        options,
        labels: map(&network.labels),
        ..NetworkCreateRequest::default()
    }
}

/// Make it; the words for the answer, or why not.
pub async fn make(
    docker: &Docker,
    request: &StorageCreateRequest,
    allowed: &[String],
    bind_roots: &[String],
) -> Result<String, String> {
    if let Some(why) = refusal(request, allowed, bind_roots) {
        return Err(why);
    }
    match &request.made {
        Made::Volume(volume) => {
            docker
                .create_volume(volume_body(volume))
                .await
                .map_err(|error| format!("can't make the volume {}: {error}", volume.name))?;
            Ok(format!("made the volume {}", volume.name))
        }
        Made::Network(network) => {
            docker
                .create_network(network_body(network))
                .await
                .map_err(|error| format!("can't make the network {}: {error}", network.name))?;
            Ok(format!("made the network {}", network.name))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn macvlan_sits_on_its_parent() {
        let body = network_body(&NetworkSpec {
            name: "lan".into(),
            driver: NetworkDriver::Macvlan,
            subnet: "192.0.2.0/24".into(),
            gateway: "192.0.2.1".into(),
            ip_range: String::new(),
            internal: false,
            parent: "eth0".into(),
            labels: Vec::new(),
        });
        assert_eq!(body.driver.as_deref(), Some("macvlan"));
        assert_eq!(
            body.options.unwrap().get("parent").map(String::as_str),
            Some("eth0")
        );
        let config = body.ipam.unwrap().config.unwrap();
        assert_eq!(config[0].gateway.as_deref(), Some("192.0.2.1"));
        assert_eq!(config[0].ip_range, None);
    }

    #[test]
    fn a_plain_volume_is_local_with_nothing_else() {
        let body = volume_body(&VolumeSpec {
            name: "data".into(),
            options: Vec::new(),
            labels: Vec::new(),
        });
        assert_eq!(body.driver.as_deref(), Some("local"));
        assert_eq!(body.driver_opts, None);
        assert_eq!(body.labels, None);
    }
}
