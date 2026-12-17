#![allow(clippy::unwrap_used)]
use super::*;

#[test]
fn debug_never_prints_the_password() {
    let request = RegistryLoginRequest {
        id: 1,
        at: 2,
        registry: "registry.example.com".into(),
        username: "robot".into(),
        password: ["sw0rd", "fish-", "42"].concat(),
    };
    let shown = format!("{request:?}");
    assert!(!shown.contains("sw0rdfish-42"), "{shown}");
    assert!(shown.contains("hidden"));
}

#[test]
fn registries_are_host_and_port_only() {
    let n = |text: &str| normal_registry(text);
    assert_eq!(
        n("Registry.Example.com").as_deref(),
        Some("registry.example.com")
    );
    assert_eq!(
        n("https://registry.example.com:5000/").as_deref(),
        Some("registry.example.com:5000")
    );
    for hub in [
        "docker.io",
        "index.docker.io",
        "registry-1.docker.io",
        "https://index.docker.io/v1/",
    ] {
        assert_eq!(n(hub).as_deref(), Some("docker.io"), "{hub}");
    }
    for bad in [
        "",
        "registry.example.com/team",
        "user@registry.example.com",
        "http://x/y",
        "a b",
        "x:0",
        "x:99999",
        ".x",
        "x:",
    ] {
        assert_eq!(n(bad), None, "{bad}");
    }
}

#[test]
fn a_login_list_never_has_a_password_field() {
    let login = RegistryLogin {
        registry: "docker.io".into(),
        username: "robot".into(),
        from_host_file: false,
        added_at: Some(1),
        last_used_at: None,
        last_result: None,
    };
    let json = serde_json::to_string(&login).unwrap();
    assert!(!json.contains("password"), "{json}");
}
