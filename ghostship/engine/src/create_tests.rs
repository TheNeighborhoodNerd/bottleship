#![allow(clippy::unwrap_used)]

use super::*;
use ghostship_proto::create::{parse_binds, parse_env, parse_ports};

fn spec() -> ContainerSpec {
    ContainerSpec {
        name: "web".into(),
        image: "docker.io/library/nginx:1.27".into(),
        ports: parse_ports("8080:80\n5353:53/udp").unwrap(),
        binds: parse_binds("web-data:/data:ro").unwrap(),
        env: parse_env("TZ=UTC\nAPI_TOKEN").unwrap(),
        networks: vec!["front".into(), "back".into()],
        restart_policy: "unless-stopped".into(),
        ..ContainerSpec::default()
    }
}

#[test]
fn the_body_says_what_the_form_said() {
    let kept = HashMap::from([("API_TOKEN".to_string(), "kept-value".to_string())]);
    let (body, later) = body_for(&spec(), &kept);
    let env = body.env.unwrap();
    assert!(env.contains(&"TZ=UTC".to_string()));
    assert!(env.contains(&"API_TOKEN=kept-value".to_string()));
    let host = body.host_config.unwrap();
    assert_eq!(host.binds.unwrap(), ["web-data:/data:ro"]);
    let ports = host.port_bindings.unwrap();
    assert_eq!(
        ports["80/tcp"].as_ref().unwrap()[0].host_port.as_deref(),
        Some("8080")
    );
    assert!(ports.contains_key("53/udp"));
    assert_eq!(
        host.restart_policy.unwrap().name,
        Some(RestartPolicyNameEnum::UNLESS_STOPPED)
    );
    assert_eq!(host.network_mode.as_deref(), Some("front"));
    assert_eq!(later.len(), 1);
    assert_eq!(later[0].0, "back");
}

#[test]
fn a_kept_value_missing_is_left_out() {
    let (body, _) = body_for(&spec(), &HashMap::new());
    let env = body.env.unwrap();
    assert!(!env.iter().any(|line| line.starts_with("API_TOKEN")));
}

#[test]
fn host_network_joins_nothing_else() {
    let mut asked = spec();
    asked.networks = vec!["host".into(), "back".into()];
    let (body, later) = body_for(&asked, &HashMap::new());
    assert_eq!(
        body.host_config.unwrap().network_mode.as_deref(),
        Some("host")
    );
    assert!(body.networking_config.is_none());
    assert!(later.is_empty());
}
