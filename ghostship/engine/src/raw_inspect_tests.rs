#![allow(clippy::unwrap_used)]

use super::*;
use serde_json::json;

fn target(labels: &[(&str, &str)]) -> Target {
    Target {
        id: "0123456789abcdef".into(),
        name: "web".into(),
        images: vec!["example.com/web:1".into()],
        labels: labels
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    }
}

fn invented(parts: &[&str]) -> String {
    parts.concat()
}

fn found(value: &str) -> Value {
    json!({
        "Name": "/web",
        "Config": {
            "Env": [format!("API_TOKEN={value}"), format!("MY_THING={value}"), "TZ=UTC"],
            "Labels": { "ghostship.hide-env": "MY_THING" }
        },
        "HostConfig": { "Binds": ["/srv/web:/data"] }
    })
}

#[test]
fn raw_inspect_hides_like_details() {
    let value = invented(&["hun", "ter", "-two"]);
    let labelled = target(&[("ghostship.hide-env", "MY_THING")]);
    let (text, cut) = raw_from(found(&value), &labelled, "").unwrap();
    assert!(!cut);
    assert!(!text.contains(&value), "{text}");
    assert!(text.contains("MY_THING=hidden"));
    assert!(text.contains("TZ=UTC"));
    assert!(text.contains("/srv/web:/data"));
}

#[test]
fn a_protected_containers_env_and_labels_are_withheld() {
    let value = invented(&["plain", "-words"]);
    let protected = target(&[("ghostship.protected", "true")]);
    let (text, _) = raw_from(found(&value), &protected, "").unwrap();
    assert!(!text.contains("TZ=UTC"), "{text}");
    assert!(text.contains("\"Env\":\"hidden\""));
    let allowed = target(&[
        ("ghostship.protected", "true"),
        ("ghostship.allow", "inspect"),
    ]);
    let (text, _) = raw_from(found(&value), &allowed, "").unwrap();
    assert!(text.contains("TZ=UTC"));
}
