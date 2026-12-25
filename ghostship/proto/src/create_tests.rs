#![allow(clippy::unwrap_used)]

use super::*;

fn spec() -> ContainerSpec {
    ContainerSpec {
        name: "web".into(),
        image: "docker.io/library/nginx:1.27".into(),
        command: split_command("nginx -g 'daemon off;'").unwrap(),
        ports: parse_ports("8080:80").unwrap(),
        binds: parse_binds("web-data:/data\n/srv/web:/srv:ro").unwrap(),
        env: parse_env("TZ=UTC\nAPI_TOKEN").unwrap(),
        restart_policy: "always".into(),
        ..ContainerSpec::default()
    }
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_string()).collect()
}

#[test]
fn command_lines_split_like_a_shell() {
    assert_eq!(
        split_command("nginx -g 'daemon off;'").unwrap(),
        ["nginx", "-g", "daemon off;"]
    );
    assert_eq!(split_command(r#"echo "" x"#).unwrap(), ["echo", "", "x"]);
    assert!(split_command("echo 'open").is_none());
    let words = vec![
        "say".to_string(),
        "two words".into(),
        "a\"quote".into(),
        String::new(),
    ];
    assert_eq!(split_command(&shell_words(&words)).unwrap(), words);
}

#[test]
fn form_text_is_read_and_checked() {
    let env = parse_env("TZ=UTC\nAPI_TOKEN").unwrap();
    assert_eq!(env[1].value, None);
    assert!(parse_env("1BAD=x").is_none());
    assert!(parse_binds("data").is_none());
    assert!(parse_binds("data:/d:rx").is_none());
    assert_eq!(parse_memory("512m"), Some(512 * 1024 * 1024));
    assert_eq!(parse_memory(""), Some(0));
    assert_eq!(parse_cpus("1.5"), Some(1_500_000_000));
    assert!(parse_cpus("-1").is_none());
    assert_eq!(parse_list("a, b\nc"), ["a", "b", "c"]);
}

#[test]
fn privileged_needs_the_more_power_review() {
    let mut asked = spec();
    asked.binds.retain(|bind| !bind.source.starts_with('/'));
    assert!(refusal(&asked, &words(&["create"]), &[]).is_none());
    asked.privileged = true;
    let refused = refusal(&asked, &words(&["create"]), &[]).unwrap();
    assert!(refused.contains("stack_powers") && refused.contains("privileged"));
    assert!(refusal(&asked, &words(&["create", "stack_powers"]), &[]).is_none());
    assert!(refusal(&asked, &words(&["stack_powers"]), &[]).is_some());
}

#[test]
fn binds_outside_allowed_folders_are_refused() {
    let asked = spec();
    let refused = refusal(&asked, &words(&["create"]), &[]).unwrap();
    assert!(refused.contains("/srv/web"));
    assert!(refusal(&asked, &words(&["create"]), &words(&["/srv"])).is_none());
    let mut sneaky = spec();
    sneaky.binds = parse_binds("/srv/../etc:/x").unwrap();
    assert!(refusal(&sneaky, &words(&["create"]), &words(&["/srv"])).is_some());
}

#[test]
fn host_network_is_a_power_not_a_mistake() {
    let mut asked = spec();
    asked.binds.clear();
    asked.networks = vec!["host".into()];
    assert!(spec_problem(&asked).is_none());
    assert!(refusal(&asked, &words(&["create"]), &[]).is_some());
    asked.networks = vec!["ns:/proc/1/ns/net".into()];
    assert!(spec_problem(&asked).is_some());
}

#[test]
fn create_on_podman_writes_a_quadlet() {
    let text = quadlet_text(&spec());
    assert!(
        text.starts_with("[Container]\nContainerName=web\nImage=docker.io/library/nginx:1.27\n")
    );
    assert!(text.contains("Exec=nginx -g \"daemon off;\"\n"));
    assert!(text.contains("PublishPort=8080:80/tcp\n"));
    assert!(text.contains("Volume=/srv/web:/srv:ro\n"));
    assert!(text.contains("Environment=TZ=UTC\n"));
    // A kept value is never written: Bottleship never had it.
    assert!(text.contains("# Environment=API_TOKEN="));
    assert!(text.contains("[Service]\nRestart=always\n"));
    assert!(text.ends_with("[Install]\nWantedBy=default.target\n"));
}

#[test]
fn plain_create_with_always_warns_about_podman_restart() {
    assert!(restart_needs_podman_restart(&spec(), true));
    assert!(!restart_needs_podman_restart(&spec(), false));
}

#[test]
fn create_request_refuses_unknown_fields() {
    let wrong = serde_json::json!({ "id": 1, "at": 0, "container": "web", "pull": true, "x": 1 });
    assert!(serde_json::from_value::<RecreateRequest>(wrong).is_err());
}

#[test]
fn a_ports_address_is_an_address_or_nothing() {
    let with = |ip: &str| {
        let mut asked = spec();
        asked.ports = parse_ports("8080:80").unwrap();
        asked.ports[0].host_ip = Some(ip.to_string());
        spec_problem(&asked)
    };
    for ip in ["", "127.0.0.1", "::1", "0.0.0.0"] {
        assert_eq!(with(ip), None, "{ip:?}");
    }
    for ip in [
        "127.0.0.1\nVolume=/:/host",
        "localhost",
        " 127.0.0.1",
        "[::1]",
    ] {
        assert!(with(ip).is_some(), "{ip:?}");
    }
}
