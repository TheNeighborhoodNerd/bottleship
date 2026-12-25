#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;

use ghostship_proto::stacks::check::{check_compose_files, check_quadlet_files};
use ghostship_proto::stacks::powers::Limits;
use ghostship_proto::stacks::{Engine, StackKind};

use super::*;

/// A made-up machine that lets stacks mount the templates' default folders.
fn roots() -> Limits {
    Limits::new(
        &[],
        &["/srv/media".to_string(), "/srv/paperless".to_string()],
    )
}

/// What the form sends when nothing is typed: the time zone it fills in
/// (every template's time zone field is `timezone`; `starting_values`
/// fills it with Bottleship's own). An empty time zone is refused.
fn no_values() -> BTreeMap<String, String> {
    values(&[])
}

fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    std::iter::once(("timezone", "UTC"))
        .chain(pairs.iter().copied())
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[test]
fn every_built_in_template_reads() {
    assert_eq!(all().len(), BUILT_IN.len());
    for (key, text) in BUILT_IN {
        let template: Template =
            serde_json::from_str(text).unwrap_or_else(|error| panic!("{key}: {error}"));
        assert_eq!(template.key, key, "file name and key differ");
        assert_eq!(template.format, 1);
        assert!(template.quadlet.is_some() || template.compose.is_some());
        let mut keys: Vec<&str> = template.fields.iter().map(|f| f.key.as_str()).collect();
        let count = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), count, "{key}: a field key twice");
    }
}

#[test]
fn every_template_renders_and_passes_ghostships_checks() {
    for template in all() {
        for (engine, rootless, selinux) in [
            (Engine::Podman, true, false),
            (Engine::Podman, false, true),
            (Engine::Docker, false, false),
        ] {
            let Some(kind) = template.kind_for(engine) else {
                continue;
            };
            let rendered = render(
                template,
                engine,
                rootless,
                selinux,
                "demo",
                &no_values(),
                &roots(),
            )
            .unwrap_or_else(|failed| panic!("{}: {failed:?}", template.key));
            assert_eq!(rendered.kind, kind);
            for file in &rendered.files {
                assert!(
                    !file.text.contains("{{"),
                    "{} {}: a fill was left",
                    template.key,
                    file.name
                );
            }
            let checked = match kind {
                StackKind::Quadlet => check_quadlet_files(&rendered.files, &roots()),
                StackKind::Compose => check_compose_files(&rendered.files, &roots()),
            };
            assert!(
                checked.is_ok(),
                "{} on {engine:?}: {:?}",
                template.key,
                checked.err().map(|refused| refused.words())
            );
        }
    }
}

#[test]
fn a_folder_outside_the_machines_roots_fails_on_its_own_field() {
    let jellyfin = find("jellyfin").unwrap();
    let failed = render(
        jellyfin,
        Engine::Podman,
        true,
        false,
        "films",
        &values(&[("media", "/opt/elsewhere/films")]),
        &roots(),
    )
    .unwrap_err();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0], jellyfin.fields[0].label);
    // No roots at all: the default folder isn't allowed either.
    assert!(
        render(
            jellyfin,
            Engine::Podman,
            true,
            false,
            "films",
            &no_values(),
            &Limits::default()
        )
        .is_err()
    );
    // With stack_powers, any ordinary folder will do.
    let powers = Limits::new(&["stack_powers".to_string()], &[]);
    assert!(
        render(
            jellyfin,
            Engine::Podman,
            true,
            false,
            "films",
            &values(&[("media", "/opt/elsewhere/films")]),
            &powers
        )
        .is_ok()
    );
}

#[test]
fn empty_passwords_are_made_and_named() {
    let paperless = find("paperless-ngx").unwrap();
    let rendered = render(
        paperless,
        Engine::Docker,
        false,
        false,
        "papers",
        &no_values(),
        &roots(),
    )
    .unwrap();
    assert_eq!(rendered.made_passwords.len(), 2);
    let text = &rendered.files[0].text;
    let line = text
        .lines()
        .find(|line| line.contains("PAPERLESS_ADMIN_PASSWORD"))
        .unwrap();
    let made = line.split('"').nth(1).unwrap();
    assert_eq!(made.chars().count(), MADE_PASSWORD_CHARS);
    assert!(made.chars().all(|c| c.is_ascii_alphanumeric()));
}

#[test]
fn values_are_kept_as_text_in_both_forms() {
    let paperless = find("paperless-ngx").unwrap();
    let typed = values(&[("admin_user", "sam%h"), ("admin_password", "pa$$\"word9")]);
    let quadlet = render(
        paperless,
        Engine::Podman,
        true,
        false,
        "papers",
        &typed,
        &roots(),
    )
    .unwrap();
    let app = quadlet
        .files
        .iter()
        .find(|file| file.name == "paperless-app.container")
        .unwrap();
    assert!(app.text.contains("PAPERLESS_ADMIN_USER=sam%%h"));
    let compose = render(
        paperless,
        Engine::Docker,
        false,
        false,
        "papers",
        &typed,
        &roots(),
    )
    .unwrap();
    assert!(
        compose.files[0]
            .text
            .contains(r#"PAPERLESS_ADMIN_PASSWORD: "pa$$$$\"word9""#)
    );
}

#[test]
fn the_machine_fills_its_own_values() {
    let jellyfin = find("jellyfin").unwrap();
    let rootless = render(
        jellyfin,
        Engine::Podman,
        true,
        true,
        "films",
        &no_values(),
        &roots(),
    )
    .unwrap();
    let all_text: String = rootless.files.iter().map(|f| f.text.as_str()).collect();
    assert!(all_text.contains("WantedBy=default.target"));
    let rootful = render(
        jellyfin,
        Engine::Podman,
        false,
        false,
        "films",
        &no_values(),
        &roots(),
    )
    .unwrap();
    let all_text: String = rootful.files.iter().map(|f| f.text.as_str()).collect();
    assert!(all_text.contains("WantedBy=multi-user.target"));
}

#[test]
fn values_are_checked() {
    let field = |kind: FieldKind| Field {
        key: "x".to_string(),
        label: "X".to_string(),
        help: None,
        kind,
        default: None,
        required: true,
        options: vec!["true".to_string(), "false".to_string()],
    };
    assert_eq!(
        checked(&field(FieldKind::Port), "8096").as_deref(),
        Some("8096")
    );
    for bad in ["0", "65536", "80 80", "+80", ""] {
        assert!(checked(&field(FieldKind::Port), bad).is_none(), "{bad}");
    }
    assert!(checked(&field(FieldKind::Folder), "/srv/media/tv").is_some());
    for bad in [
        "srv/media",
        "/srv/../etc",
        "/etc/fake",
        "/",
        "/srv/a b",
        "/srv/a:b",
        "/srv/$HOME",
    ] {
        assert!(checked(&field(FieldKind::Folder), bad).is_none(), "{bad}");
    }
    assert!(checked(&field(FieldKind::Timezone), "Europe/Berlin").is_some());
    assert!(checked(&field(FieldKind::Timezone), "Moon/Base").is_none());
    assert!(checked(&field(FieldKind::Password), "short").is_none());
    assert!(checked(&field(FieldKind::Password), "long enough9").is_none());
    assert!(checked(&field(FieldKind::Choice), "false").is_some());
    assert!(checked(&field(FieldKind::Choice), "maybe").is_none());
    assert!(checked(&field(FieldKind::Text), "a\u{7}b").is_none());
}

#[test]
fn search_and_categories() {
    assert!(matching("jelly", "").iter().any(|t| t.key == "jellyfin"));
    assert!(matching("", "no such category").is_empty());
    let cats = categories();
    let mut sorted = cats.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(cats, sorted);
}

#[test]
fn starting_values_use_the_sites_zone() {
    let radarr = find("radarr").unwrap();
    let start = starting_values(radarr, Some("Pacific/Auckland"));
    assert_eq!(
        start.get("timezone").map(String::as_str),
        Some("Pacific/Auckland")
    );
    assert_eq!(start.get("port").map(String::as_str), Some("7878"));
    let start = starting_values(radarr, None);
    assert_eq!(start.get("timezone").map(String::as_str), Some("UTC"));
}

#[test]
fn every_template_file_is_listed() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let mut on_disk: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".json").map(str::to_string)
        })
        .collect();
    on_disk.sort();
    let mut built_in: Vec<String> = BUILT_IN.iter().map(|(key, _)| key.to_string()).collect();
    built_in.sort();
    assert_eq!(on_disk, built_in);
}

#[test]
fn quadlet_templates_follow_the_podman_study() {
    for template in all() {
        for rootless in [true, false] {
            let Ok(rendered) = render(
                template,
                Engine::Podman,
                rootless,
                false,
                "demo",
                &no_values(),
                &roots(),
            ) else {
                continue;
            };
            for file in &rendered.files {
                assert!(!file.text.contains("Memory="), "{}", file.name);
                if !rootless {
                    assert!(!file.text.contains("UserNS=keep-id"), "{}", file.name);
                }
                if file.name.ends_with(".container") {
                    assert!(file.text.contains("AutoUpdate=registry"), "{}", file.name);
                    for line in file.text.lines().filter(|line| line.starts_with("Image=")) {
                        let image = line.trim_start_matches("Image=");
                        let host = image.split('/').next().unwrap();
                        assert!(
                            host.contains('.') && image.contains('/'),
                            "{}: {image} has no registry host",
                            file.name
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn compose_templates_never_build() {
    for template in all() {
        if let Some(compose) = &template.compose {
            assert!(!compose.contains("build:"), "{}", template.key);
        }
    }
}

/// Run by hand on a machine with Podman:
/// `cargo test --lib templates_pass_the_generator -- --ignored`.
#[test]
#[ignore = "needs /usr/libexec/podman/quadlet"]
fn templates_pass_the_generator() {
    for template in all() {
        for rootless in [true, false] {
            let Ok(rendered) = render(
                template,
                Engine::Podman,
                rootless,
                false,
                "demo",
                &no_values(),
                &roots(),
            ) else {
                continue;
            };
            let temp = tempfile::tempdir().unwrap();
            for file in &rendered.files {
                std::fs::write(temp.path().join(&file.name), &file.text).unwrap();
            }
            let mut command = std::process::Command::new("/usr/libexec/podman/quadlet");
            command.env("QUADLET_UNIT_DIRS", temp.path()).arg("-dryrun");
            if rootless {
                command.arg("-user");
            }
            let output = command.output().unwrap();
            assert!(
                output.status.success(),
                "{} rootless={rootless}: {}",
                template.key,
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

fn stack_file(name: &str, text: &str) -> StackFile {
    StackFile {
        name: name.into(),
        text: text.into(),
    }
}

#[test]
fn template_from_stack_keeps_no_secrets() {
    let secret = ["hun", "ter", "-two"].concat();
    let quadlet = vec![
        stack_file(
            "web.container",
            &format!(
                "[Container]\nImage=example.com/web:1\nEnvironment=TZ=UTC DB_PASSWORD={secret}\nEnvironment=\"API_TOKEN={secret}\"\n"
            ),
        ),
        stack_file(".env", &format!("DB_PASSWORD={secret}\n")),
    ];
    let made = from_stack("my-web", "My web", StackKind::Quadlet, &quadlet).unwrap();
    let file = to_file(&made);
    assert!(!file.contains(&secret), "{file}");
    assert!(!file.contains(".env"));
    let keys: Vec<&str> = made.fields.iter().map(|field| field.key.as_str()).collect();
    assert_eq!(keys, vec!["db_password", "api_token"]);
    assert!(
        made.fields
            .iter()
            .all(|field| field.kind == FieldKind::Password)
    );
    // Kept as a file, it reads back as a template, and fills in.
    let back = parse_custom("my-web", &file).unwrap();
    assert_eq!(back.fields.len(), 2);
    let text = &back.quadlet.as_ref().unwrap()["web.container"];
    assert!(
        text.contains("TZ=UTC DB_PASSWORD={{db_password}}"),
        "{text}"
    );

    let compose = vec![stack_file(
        "compose.yaml",
        &format!(
            "services:\n  db:\n    image: postgres:17\n    environment:\n      POSTGRES_PASSWORD: {secret}\n      POSTGRES_USER: app\n  web:\n    environment:\n      - SECRET_KEY={secret}\n      - FROM_FILE=${{FROM_FILE}}\n"
        ),
    )];
    let made = from_stack("my-db", "My db", StackKind::Compose, &compose).unwrap();
    let file = to_file(&made);
    assert!(!file.contains(&secret), "{file}");
    let text = made.compose.as_deref().unwrap();
    assert!(text.contains("POSTGRES_PASSWORD: {{postgres_password}}"));
    assert!(text.contains("POSTGRES_USER: app"));
    assert!(text.contains("- SECRET_KEY=\n"));
    assert!(made.note.is_some());
}

#[test]
fn the_starter_is_a_good_template() {
    let starter = starter();
    let text = to_file(&starter);
    assert_eq!(key_in(&text).as_deref(), Some(starter.key.as_str()));
    let parsed = parse_custom(&starter.key, &text).unwrap();
    let values = BTreeMap::from([("port".to_string(), "8080".to_string())]);
    let rendered = render(
        &parsed,
        Engine::Podman,
        true,
        false,
        "mine",
        &values,
        &Limits::new(&[], &[]),
    )
    .unwrap();
    assert!(
        rendered.files[0].text.contains("PublishPort=8080:80"),
        "{:?}",
        rendered.files
    );
    let rendered = render(
        &parsed,
        Engine::Docker,
        false,
        false,
        "mine",
        &values,
        &Limits::new(&[], &[]),
    )
    .unwrap();
    assert!(rendered.files[0].text.contains("published: \"8080\""));
}

#[test]
fn custom_templates_are_checked_like_built_in_ones() {
    let made = from_stack(
        "mine",
        "Mine",
        StackKind::Compose,
        &[stack_file("compose.yaml", "services: {}\n")],
    )
    .unwrap();
    assert!(parse_custom("mine", &to_file(&made)).is_ok());
    // Not under another key, not a built-in key, not without files.
    assert!(parse_custom("other", &to_file(&made)).is_err());
    let jellyfin = from_stack(
        "jellyfin",
        "J",
        StackKind::Compose,
        &[stack_file("compose.yaml", "services: {}\n")],
    )
    .unwrap();
    assert!(parse_custom("jellyfin", &to_file(&jellyfin)).is_err());
    let empty = from_stack("empty", "Empty", StackKind::Compose, &[]).unwrap();
    assert!(parse_custom("empty", &to_file(&empty)).is_err());
}
