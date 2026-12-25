use super::*;
use ghostship_proto::registries::RegistryLogin;

fn machine(id: &str, features: &[&str], allowed: &[&str]) -> Machine {
    Machine {
        id: id.into(),
        name: "box".into(),
        paired: true,
        hostname: String::new(),
        version: String::new(),
        os: String::new(),
        arch: String::new(),
        allowed: allowed.iter().map(|word| (*word).to_string()).collect(),
        made_at: 0,
        paired_at: Some(0),
        last_seen: None,
        containers: Vec::new(),
        containers_at: None,
        containers_problem: None,
        containers_problem_facts: None,
        unlocked_until: None,
        watcher: false,
        reach: String::new(),
        features: features.iter().map(|word| (*word).to_string()).collect(),
    }
}

#[test]
fn registry_section_lists_without_passwords() {
    let id = "machine-registry-list";
    machines::registries::keep(
        id,
        10,
        &[
            RegistryLogin {
                registry: "ghcr.io".into(),
                username: "robot".into(),
                from_host_file: false,
                added_at: Some(1),
                last_used_at: None,
                last_result: None,
            },
            RegistryLogin {
                registry: "registry.example.com:5000".into(),
                username: "builder".into(),
                from_host_file: true,
                added_at: None,
                last_used_at: None,
                last_result: None,
            },
        ],
    );
    let page = section(&machine(id, &[FEATURE_REGISTRIES], &["registries"])).into_string();
    assert!(page.contains("ghcr.io") && page.contains("robot"));
    assert!(
        page.contains(words::REGISTRIES_FROM_HERE) && page.contains(words::REGISTRIES_FROM_FILE)
    );
    // Remove only for the one added here.
    assert_eq!(page.matches(ADMIN_MACHINES_REGISTRY_REMOVE).count(), 1);
    // The password box is empty and new.
    assert!(page.contains("autocomplete=\"new-password\""));
    let password_input = page.split("type=\"password\"").nth(1).unwrap_or("");
    assert!(
        !password_input
            .split('>')
            .next()
            .unwrap_or("")
            .contains("value="),
        "{page}"
    );
    assert!(page.contains("one-time-code"));
}

#[test]
fn the_section_says_why_it_cant_be_used() {
    let older = section(&machine("m-old", &[], &["registries"])).into_string();
    assert!(older.contains(words::REGISTRIES_OLDER));
    let off = section(&machine("m-off", &[FEATURE_REGISTRIES], &["update"])).into_string();
    assert!(off.contains(words::REGISTRIES_OFF));
    assert!(!off.contains(ADMIN_MACHINES_REGISTRY_ADD));
    let unsent =
        section(&machine("m-unsent", &[FEATURE_REGISTRIES], &["registries"])).into_string();
    assert!(unsent.contains(words::REGISTRIES_NOT_SENT));
}

#[test]
fn the_password_never_rides_along() {
    let secret = ["hunter", "-", "two"].concat();
    let answers = FormAnswers::from_pairs(vec![
        ("id".into(), "m1".into()),
        ("registry".into(), "ghcr.io".into()),
        (PASSWORD.into(), secret.clone()),
    ]);
    let rest = without_password(&answers);
    assert!(
        rest.pairs()
            .all(|(name, value)| name != PASSWORD && value != secret)
    );
    assert_eq!(answer(&rest, "registry"), "ghcr.io");
}

#[test]
fn codes_are_six_digits_or_none() {
    let with = |code: &str| FormAnswers::from_pairs(vec![("code".into(), code.into())]);
    assert_eq!(code_of(&with("")), Ok(None));
    assert_eq!(code_of(&with("123 456")), Ok(Some("123456".into())));
    assert_eq!(code_of(&with("12345")), Err(()));
    assert_eq!(code_of(&with("12345a")), Err(()));
}
