#![allow(clippy::unwrap_used)]

use super::*;

fn file(name: &str, text: &str) -> StackFile {
    StackFile {
        name: name.into(),
        text: text.into(),
    }
}

fn secret() -> String {
    ["hun", "ter", "-two"].concat()
}

#[test]
fn block_values_go_whole() {
    let pw = secret();
    let text = format!(
        "services:\n  db:\n    environment:\n      DB_PASSWORD: |\n        line-one\n        {pw}\n      TZ: UTC\n"
    );
    let out = strip(&[file("compose.yaml", &text)], Fill::Field).unwrap();
    let text = &out.files[0].text;
    assert!(!text.contains(&pw), "{text}");
    assert!(!text.contains("line-one"), "{text}");
    assert!(text.contains("DB_PASSWORD: {{db_password}}"), "{text}");
    assert!(text.contains("      TZ: UTC"), "{text}");
}

#[test]
fn addresses_with_a_login_are_secrets() {
    let pw = secret();
    assert!(secret_value(&format!("postgres://app:{pw}@db:5432/app")));
    assert!(secret_value(&format!("https://{pw}@example.com/")));
    assert!(!secret_value("https://example.com/a@b"));
    assert!(!secret_value("postgres://db:5432/app"));
    let text = format!(
        "services:\n  web:\n    environment:\n      DATABASE_URL: postgres://app:{pw}@db/app\n      - REDIS=redis://:{pw}@cache\n"
    );
    let out = strip(&[file("compose.yaml", &text)], Fill::Field).unwrap();
    assert!(!out.files[0].text.contains(&pw), "{}", out.files[0].text);
    let quadlet = format!("[Container]\nEnvironment=DATABASE_URL=postgres://app:{pw}@db/app\n");
    let out = strip(&[file("web.container", &quadlet)], Fill::Blank).unwrap();
    assert!(!out.files[0].text.contains(&pw));
    assert!(out.files[0].text.contains("Environment=DATABASE_URL=\n"));
    assert_eq!(out.emptied, vec!["DATABASE_URL"]);
}

#[test]
fn labels_and_kube_values_are_checked() {
    let pw = secret();
    let quadlet = format!("[Container]\nLabel=traefik.basicauth.users=admin:{pw}\n");
    let out = strip(&[file("web.container", &quadlet)], Fill::Blank).unwrap();
    assert!(!out.files[0].text.contains(&pw), "{}", out.files[0].text);
    let kube = format!(
        "apiVersion: v1\nkind: Pod\nspec:\n  containers:\n    - name: db\n      env:\n        - name: DB_PASSWORD\n          value: {pw}\n        - name: TZ\n          value: UTC\n"
    );
    let out = strip(&[file("db.yaml", &kube)], Fill::Blank).unwrap();
    let text = &out.files[0].text;
    assert!(!text.contains(&pw), "{text}");
    assert!(text.contains("          value: \"\"\n"), "{text}");
    assert!(text.contains("value: UTC"), "{text}");
    assert!(text.contains("    - name: db\n"), "{text}");
}

#[test]
fn kube_secrets_and_env_files_never_go() {
    let kube = "apiVersion: v1\nkind: \"Secret\"\nstringData:\n  a: b\n";
    assert!(strip(&[file("s.yaml", kube)], Fill::Blank).is_err());
    assert!(strip(&[file("s.yaml", kube)], Fill::Field).is_err());
    let out = strip(
        &[
            file(".env", "A=1\n"),
            file("app.env", "B=2\n"),
            file("compose.yaml", "services: {}\n"),
        ],
        Fill::Blank,
    )
    .unwrap();
    assert_eq!(out.files.len(), 1);
}

#[test]
fn structure_and_borrowed_values_stay() {
    let text = "services:\n  web:\n    image: example.com/web:1\n    environment:\n      API_KEY: ${API_KEY}\n    secrets:\n      - key\n";
    let out = strip(&[file("compose.yaml", text)], Fill::Field).unwrap();
    assert_eq!(out.files[0].text, text);
    assert!(out.fields.is_empty());
}
