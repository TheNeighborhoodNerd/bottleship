#![allow(clippy::unwrap_used)]

use super::*;
use serde_json::json;

fn invented(parts: &[&str]) -> String {
    parts.concat()
}

#[test]
fn raw_inspect_hides_like_details() {
    let secret = invented(&["hun", "ter", "-two"]);
    let jwt = invented(&[
        "eyJhbGciOiJIUzI1NiJ9",
        ".",
        "eyJzdWIiOiIxMjM0NTY3ODkwIn0",
        ".",
        "c2lnbmF0dXJlLXZhbHVl",
    ]);
    let digest = invented(&["sha256:", &"ab12".repeat(16)]);
    let mut tree = json!({
        "Id": digest,
        "Config": {
            "Env": [format!("DB_PASSWORD={secret}"), "TZ=UTC", format!("EXTRA={secret}")],
            "Labels": { "app.api_key": secret, "app.name": "web" },
            "Cmd": ["serve", format!("--token={jwt}")],
            "Healthcheck": { "Test": ["CMD", format!("https://robot:{secret}@example.com/up")] }
        },
        "Deep": { "a": [ { "b": { "client_secret": secret, "pin": 1234 } } ] },
    });
    let hidden = hide_tree(&mut tree, "", &["EXTRA".to_string()]);
    let text = tree.to_string();
    assert!(!text.contains(&secret), "{text}");
    assert!(!text.contains(&jwt), "{text}");
    assert!(hidden >= 6, "{hidden}");
    // What isn't secret stays, the image digest too.
    assert!(text.contains("TZ=UTC"));
    assert!(text.contains("\"app.name\":\"web\""));
    assert!(text.contains(&digest));
    assert!(text.contains("EXTRA=hidden"));
    assert!(text.contains("robot:hidden@example.com"));
}

#[test]
fn raw_inspect_fits_pages() {
    let small = json!({ "Name": "web" });
    assert!(!fit(small).unwrap().1);
    let long = "x".repeat(5_000);
    let big = json!({ "Many": vec![long; 40] });
    let (text, cut) = fit(big).unwrap();
    assert!(cut);
    assert!(text.len() <= RAW_BUDGET);
    let huge = json!({ "Many": vec!["y".repeat(RAW_STRING); 10_000] });
    let (text, cut) = fit(huge).unwrap();
    assert!(cut && text.len() <= RAW_BUDGET);
}

#[test]
fn raw_inspect_request_refuses_unknown_fields() {
    let wrong = json!({ "id": 1, "at": 0, "container": "web", "extra": true });
    assert!(serde_json::from_value::<RawInspectRequest>(wrong).is_err());
}
