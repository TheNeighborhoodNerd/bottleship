use super::*;

fn text(key: &str) -> String {
    serde_json::json!({"format": 1, "key": key, "name": "My app", "description": "Mine", "category": "Mine", "fields": []}).to_string()
}

#[test]
fn keys_are_plain_file_names() {
    assert!(key_ok("my-app"));
    assert!(key_ok("app2"));
    assert!(!key_ok("../etc"));
    assert!(!key_ok("-app"));
    assert!(!key_ok("My-App"));
    assert!(!key_ok(&"a".repeat(41)));
}

#[test]
fn only_templates_are_written() {
    let good = TemplateAct::Write {
        key: "my-app".into(),
        text: text("my-app"),
    };
    assert_eq!(problem(&good), None);
    let other_key = TemplateAct::Write {
        key: "my-app".into(),
        text: text("other"),
    };
    assert!(problem(&other_key).is_some());
    let not_json = TemplateAct::Write {
        key: "my-app".into(),
        text: "hello".into(),
    };
    assert!(problem(&not_json).is_some());
    let huge = TemplateAct::Write {
        key: "my-app".into(),
        text: "x".repeat(MAX_TEMPLATE_BYTES + 1),
    };
    assert!(problem(&huge).is_some());
    let summary = summary_from("my-app", &text("my-app"));
    assert_eq!(
        summary.map(|summary| summary.name),
        Some("My app".to_string())
    );
}
