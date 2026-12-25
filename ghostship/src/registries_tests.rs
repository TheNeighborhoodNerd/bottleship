#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;

/// Made of parts so no scanner takes it for a real secret.
fn password() -> String {
    ["sw0rd", "fish-", "42"].concat()
}

fn auth_json(entries: &[(&str, &str, &str)], helpers: &[&str]) -> Vec<u8> {
    let auths: serde_json::Map<String, Value> = entries
        .iter()
        .map(|(registry, user, pass)| {
            (
                (*registry).to_string(),
                serde_json::json!({ "auth": base64_encode(format!("{user}:{pass}").as_bytes()) }),
            )
        })
        .collect();
    let helpers: serde_json::Map<String, Value> = helpers
        .iter()
        .map(|registry| {
            (
                (*registry).to_string(),
                Value::String("secretservice".into()),
            )
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({ "auths": auths, "credHelpers": helpers })).unwrap()
}

#[test]
fn base64_goes_both_ways() {
    for text in ["", "a", "ab", "abc", "robot:pa ss"] {
        assert_eq!(
            base64_decode(&base64_encode(text.as_bytes())).unwrap(),
            text.as_bytes()
        );
    }
    assert_eq!(base64_encode(b"user:pass"), "dXNlcjpwYXNz");
    assert_eq!(base64_decode("not base64!"), None);
}

#[test]
fn store_is_owner_only_and_survives_a_reload() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let mut store = Store::default();
    store
        .add("Registry.Example.com", "robot", &password(), 10)
        .unwrap();
    store.save(folder.path()).unwrap();
    let mode = std::fs::metadata(folder.path().join(FILE))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
    let again = Store::load(folder.path());
    assert_eq!(again, store);
    assert_eq!(
        again.credentials_for("registry.example.com"),
        Some(("robot".into(), password()))
    );
    let listed = again.listed(&[]);
    assert_eq!(listed[0].registry, "registry.example.com");
    assert_eq!(listed[0].added_at, Some(10));
}

#[test]
fn private_registry_needs_the_host_list() {
    let named = vec!["registry.home.example".to_string()];
    let private: IpAddr = "192.168.1.5".parse().unwrap();
    assert!(!address_ok(private, "registry.home.example", &[]));
    assert!(address_ok(private, "registry.home.example:5000", &named));
    assert!(!address_ok(private, "other.home.example", &named));
    assert!(!address_ok(
        "127.0.0.1".parse().unwrap(),
        "registry.home.example",
        &named
    ));
    assert!(!address_ok(
        "::1".parse().unwrap(),
        "registry.home.example",
        &named
    ));
    assert!(!address_ok(
        "169.254.169.254".parse().unwrap(),
        "registry.home.example",
        &named
    ));
    assert!(address_ok(
        "1.1.1.1".parse().unwrap(),
        "registry.example.com",
        &[]
    ));
}

#[test]
fn host_file_logins_are_listed_not_written() {
    let file = auth_json(
        &[("registry.example.com", "robot", &password())],
        &["quay.io"],
    );
    let host = host_file(&file);
    assert_eq!(host.len(), 2);
    let listed = Store::default().listed(&host);
    assert!(listed.iter().all(|login| login.from_host_file));
    let helper = listed
        .iter()
        .find(|login| login.registry == "quay.io")
        .unwrap();
    assert_eq!(
        helper.last_result.as_deref(),
        Some("uses a helper: not read")
    );
    assert_eq!(host[1].credentials(), None);
    // Forgetting the host's own login is refused.
    let mut store = Store::default();
    assert!(
        store
            .forget("registry.example.com", &host)
            .unwrap_err()
            .contains("auth.json")
    );
    // A login added here hides the host's for the same registry.
    store
        .add("registry.example.com", "other", &password(), 1)
        .unwrap();
    let listed = store.listed(&host);
    let shown: Vec<_> = listed
        .iter()
        .filter(|login| login.registry == "registry.example.com")
        .collect();
    assert_eq!(shown.len(), 1);
    assert!(!shown[0].from_host_file);
}

#[test]
fn login_limits() {
    let mut store = Store::default();
    for n in 0..MAX_LOGINS {
        store
            .add(&format!("r{n}.example.com"), "robot", &password(), 1)
            .unwrap();
    }
    assert!(
        store
            .add("r99.example.com", "robot", &password(), 1)
            .is_err()
    );
    // Replacing one that is there still works.
    assert!(
        store
            .add("r0.example.com", "robot2", &password(), 2)
            .is_ok()
    );
    let long = "p".repeat(MAX_PASSWORD + 1);
    assert!(checked("registry.example.com", "robot", &long).is_err());
    assert!(checked("registry.example.com/team", "robot", &password()).is_err());
    assert!(checked("registry.example.com", "", &password()).is_err());
}

#[test]
fn add_login_answer_never_echoes_the_password() {
    let pass = password();
    let plain_b64 = base64_encode(pass.as_bytes());
    let pair_b64 = base64_encode(format!("robot:{pass}").as_bytes());
    let leaks =
        |text: &str| text.contains(&pass) || text.contains(&plain_b64) || text.contains(&pair_b64);
    // Refused (a path): the words don't hold it.
    let refused = checked("registry.example.com/x", "robot", &pass).unwrap_err();
    assert!(!leaks(&refused), "{refused}");
    // Accepted: neither the answer nor the list Bottleship is sent.
    let mut store = Store::default();
    let said = store
        .add("registry.example.com", "robot", &pass, 1)
        .unwrap();
    assert!(!leaks(&said), "{said}");
    let host = host_file(&auth_json(&[("ghcr.io", "robot", &pass)], &[]));
    let list = ghostship_proto::FromGhostship::Registries {
        at: 1,
        logins: store.listed(&host),
    };
    let json = serde_json::to_string(&list).unwrap();
    assert!(!leaks(&json), "{json}");
    // And no Debug print of the store or a host login.
    let shown = format!("{store:?} {host:?}");
    assert!(!leaks(&shown), "{shown}");
}

#[test]
fn two_auth_files_are_both_read() {
    let first = auth_json(&[("registry.example.com", "first", &password())], &[]);
    let second = auth_json(
        &[
            ("registry.example.com", "second", &password()),
            ("ghcr.io", "robot", &password()),
        ],
        &[],
    );
    let all = host_files(&[first, second]);
    assert_eq!(all.len(), 2);
    let example = all
        .iter()
        .find(|login| login.registry == "registry.example.com")
        .unwrap();
    assert_eq!(example.username, "first");
    // Docker Hub's names are one registry.
    let hub = host_file(&auth_json(
        &[("https://index.docker.io/v1/", "robot", &password())],
        &[],
    ));
    assert_eq!(
        hub[0].registry, "docker.io",
        "Docker's own key for Docker Hub"
    );
    let hub = host_file(&auth_json(
        &[("index.docker.io", "robot", &password())],
        &[],
    ));
    assert_eq!(hub[0].registry, "docker.io");
}

/// C5 Task 9: a pull from the Images page uses the machine's own login;
/// Bottleship's request never holds one.
#[test]
fn pull_uses_the_registry_login_on_the_machine() {
    let pass = password();
    let folder = tempfile::tempdir().unwrap();
    let mut store = Store::default();
    store.add("ghcr.io", "robot", &pass, 1).unwrap();
    store.save(folder.path()).unwrap();
    let settings = crate::config::Settings {
        stack_bind_roots: Vec::new(),
        stacks_host: Vec::new(),
        bottleship: String::new(),
        allowed: Vec::new(),
        data: folder.path().to_path_buf(),
        proc_dir: std::path::PathBuf::new(),
        sys_dir: std::path::PathBuf::new(),
        disks_dir: std::path::PathBuf::new(),
        journal: std::path::PathBuf::new(),
        system_bus: String::new(),
        socket: String::new(),
        systemd: None,
        subnets: Vec::new(),
        sweep_every: crate::neighbours::SWEEP_SECONDS,
        suricata_eve: None,
        quadlets: Vec::new(),
        compose: Vec::new(),
        ssh_file: None,
        drives_file: None,
        updates_file: None,
        autoupdate_file: None,
        registry_auth: Vec::new(),
        registry_hosts: Vec::new(),
        heartbeat: None,
        units: Vec::new(),
        snmp: Vec::new(),
        checks: Vec::new(),
        stacks: Vec::new(),
        compose_stacks: None,
    };
    let login = docker_login_for(&settings, "ghcr.io/example/app:1").unwrap();
    assert_eq!(login.username.as_deref(), Some("robot"));
    assert_eq!(login.password.as_deref(), Some(pass.as_str()));
    assert!(docker_login_for(&settings, "docker.io/library/nginx:1").is_none());
    let asked = ghostship_proto::ToGhostship::Images(ghostship_proto::images::ImagesRequest {
        id: 1,
        at: 1,
        act: ghostship_proto::images::ImageAct::Pull {
            image: "ghcr.io/example/app:1".into(),
        },
    });
    let json = serde_json::to_string(&asked).unwrap();
    assert!(!json.contains(&pass) && !json.contains("robot"), "{json}");
}
