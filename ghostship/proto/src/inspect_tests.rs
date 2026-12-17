#![allow(clippy::unwrap_used)]
use super::*;

#[test]
fn secret_names_are_recognised() {
    for name in [
        "DB_PASSWORD",
        "apiKey",
        "GITHUB_TOKEN",
        "AWS_SECRET_ACCESS_KEY",
        "session_cookie",
        "SENTRY_DSN",
    ] {
        assert!(secret_name(name), "{name} should be secret");
        assert_eq!(hide_value(name, "anything"), None, "{name}");
    }
    for name in ["TZ", "PUID", "KEYBOARD_LAYOUT"] {
        assert!(!secret_name(name), "{name} should be shown");
    }
    assert_eq!(
        hide_value("TZ", "Europe/London").as_deref(),
        Some("Europe/London")
    );
    assert_eq!(
        hide_value("PASSWORD_FILE", "/run/secrets/db").as_deref(),
        Some("/run/secrets/db")
    );
    assert_eq!(hide_value("PASSWORD_FILE", "plain-text"), None);
}

#[test]
fn secret_values_hidden_whatever_the_name() {
    assert_eq!(
        hide_value("DATABASE_URL", "postgres://app:pw@db:5432/x").as_deref(),
        Some("postgres://app:hidden@db:5432/x")
    );
    assert_eq!(
        hide_value("MIRROR", "https://example.com/a@b").as_deref(),
        Some("https://example.com/a@b"),
        "an @ after the host is not a password"
    );
    // Built from parts so secret scanners never see a whole token in the source.
    let jwt = [
        "eyJhbGciOiJIUzI1NiJ9",
        "eyJzdWIiOiJpbnZlbnRlZCJ9",
        "c2lnbmF0dXJlLWludmVudGVk",
    ]
    .join(".");
    assert_eq!(hide_value("NOTE", &jwt), None);
    assert_eq!(
        hide_value("NOTE", &format!("ok token={jwt}")),
        None,
        "a JWT inside a line"
    );
    assert_eq!(hide_value("HEADER", &format!("Bearer {jwt}")), None);
    assert_eq!(
        hide_value("HOST", "web.example.com").as_deref(),
        Some("web.example.com"),
        "a dotted name is not a JWT"
    );
    assert_eq!(
        hide_value("traefik.http.middlewares.a.basicauth.users", "me:$apr1$x$y"),
        None
    );
    assert_eq!(
        hide_value("CONFIG", "-----BEGIN PRIVATE KEY-----\nMIIB"),
        None
    );
    assert_eq!(
        hide_value("SOMETHING", "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678"),
        None
    );
    assert_eq!(
        hide_value("GREETING", "hello world").as_deref(),
        Some("hello world")
    );
    assert_eq!(
        hide_value("MEDIA", "/data/media/movies/2024").as_deref(),
        Some("/data/media/movies/2024"),
        "paths are not keys"
    );
}

#[test]
fn arguments_follow_the_name_rule() {
    let args: Vec<String> = ["--password=x", "--token", "y", "--port", "80"]
        .map(String::from)
        .into();
    assert_eq!(
        hide_args(&args),
        ["--password=hidden", "--token", "hidden", "--port", "80"]
    );
    let url: Vec<String> = vec!["--db=postgres://u:pw@db/x".into(), "serve".into()];
    assert_eq!(hide_args(&url), ["--db=postgres://u:hidden@db/x", "serve"]);
}

#[test]
fn details_fit_one_message() {
    let mut details = ContainerDetails {
        name: "web".into(),
        env: (0..500)
            .map(|n| EnvVar {
                name: format!("VAR_{n:03}"),
                value: Some("v".repeat(2048)),
            })
            .collect(),
        labels: (0..200)
            .map(|n| (format!("label.{n}"), Some("l".repeat(2048))))
            .collect(),
        ..ContainerDetails::default()
    };
    fit(&mut details);
    assert!(details.cut);
    assert!(serde_json::to_vec(&details).unwrap().len() <= PAGE_BUDGET);
    assert!(serde_json::to_vec(&details).unwrap().len() < crate::MAX_MESSAGE);
    assert!(
        details
            .env
            .iter()
            .all(|env| env.value.as_ref().unwrap().len() <= MAX_VALUE)
    );
    let names: Vec<&str> = details.env.iter().map(|env| env.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "kept in order");
    assert_eq!(names.first(), Some(&"VAR_000"));
}

#[test]
fn small_details_are_not_cut() {
    let mut details = ContainerDetails {
        env: vec![EnvVar {
            name: "TZ".into(),
            value: Some("Europe/London".into()),
        }],
        ..ContainerDetails::default()
    };
    fit(&mut details);
    assert!(!details.cut);
    assert_eq!(details.env.len(), 1);
}

#[test]
fn inspect_request_refuses_unknown_fields() {
    let ok: InspectRequest = serde_json::from_str(r#"{"id":1,"at":2,"container":"web"}"#).unwrap();
    assert_eq!(ok.container, "web");
    assert!(
        serde_json::from_str::<InspectRequest>(r#"{"id":1,"at":2,"container":"web","x":1}"#)
            .is_err()
    );
}

#[test]
fn attached_password_flags_and_auth_headers_are_hidden() {
    let args: Vec<String> = [
        "mysql",
        "-pS3cretPass",
        "-uroot",
        "--header",
        "Authorization: Bearer abc",
        "-H",
        "Accept: text/plain",
        "--header=Cookie: session=xyz",
        "-p",
        "8080",
    ]
    .iter()
    .map(|word| (*word).to_owned())
    .collect();
    assert_eq!(
        hide_args(&args),
        [
            "mysql",
            "-phidden",
            "-uroot",
            "--header",
            "Authorization: hidden",
            "-H",
            "Accept: text/plain",
            "--header=Cookie: hidden",
            "-p",
            "8080",
        ]
    );
}

/// Invented secrets, made of parts so no scanner takes them for real ones.
fn invented(parts: &[&str]) -> String {
    parts.concat()
}

#[test]
fn log_lines_hide_named_secrets_in_every_form() {
    let value = invented(&["hun", "ter", "-two"]);
    for line in [
        format!("starting with PASSWORD={value} now"),
        format!("db_password = {value}"),
        format!("api_key: {value}"),
        format!("{{\"client_secret\": \"{value}\", \"user\": \"robot\"}}"),
        format!("apiKey='{value}'"),
        format!("Credential={value};"),
        format!("private_key: {value}"),
    ] {
        let shown = hide_log_line(&line);
        assert!(!shown.contains(&value), "{line} -> {shown}");
        assert!(shown.contains(HIDDEN), "{shown}");
    }
    // Names that only look alike, and plain words, stay.
    let plain = "user=robot port=8096 time: 12:30 bypass ok passed=3";
    assert_eq!(hide_log_line(plain), plain);
    assert!(hide_log_line("visit https://example.com/path").contains("https://example.com/path"));
}

#[test]
fn log_lines_hide_bearer_and_basic() {
    let token = invented(&["abc", "DEF", "123", "xyz"]);
    let shown = hide_log_line(&format!("GET / Authorization: Bearer {token} 200"));
    assert!(!shown.contains(&token), "{shown}");
    assert!(shown.ends_with(" 200"), "{shown}");
    let basic = invented(&["cm9i", "b3Q6", "c2Vj"]);
    let shown = hide_log_line(&format!("header Authorization: Basic {basic}"));
    assert!(!shown.contains(&basic), "{shown}");
    // "basic" as an ordinary word.
    assert_eq!(hide_log_line("basic setup done"), "basic setup done");
}

#[test]
fn log_lines_hide_secret_looking_words() {
    let jwt = invented(&[
        "eyJhbGciOiJIUzI1NiJ9",
        ".",
        "eyJzdWIiOiJyb2JvdCJ9",
        ".",
        "c2lnbmF0dXJlLXBhcnQtaGVyZQ",
    ]);
    let shown = hide_log_line(&format!("session {jwt} opened"));
    assert!(!shown.contains(&jwt), "{shown}");
    let run = invented(&["a1b2c3d4e5f6", "a7b8c9d0e1f2", "a3b4c5d6e7f8"]);
    assert!(!hide_log_line(&format!("key {run}")).contains(&run));
    // An image digest stays readable.
    let digest = format!("sha256:{run}{run}");
    assert!(hide_log_line(&format!("pulled {digest}")).contains(&digest));
}
