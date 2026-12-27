#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;
use crate::stacks::powers::{ALLOW_STACK_POWERS, Limits};

/// The checks as a machine without `stack_powers` or bind roots runs them.
fn check_quadlet_files(files: &[StackFile]) -> Result<Vec<StackFile>, Refusal> {
    super::check_quadlet_files(files, &Limits::default())
}

fn check_compose_files(files: &[StackFile]) -> Result<Vec<StackFile>, Refusal> {
    super::check_compose_files(files, &Limits::default())
}

fn file(name: &str, text: &str) -> StackFile {
    StackFile {
        name: name.into(),
        text: text.into(),
    }
}

fn web(extra: &str) -> StackFile {
    file(
        "web.container",
        &format!("[Container]\nImage=example.com/web:1\n{extra}"),
    )
}

fn refused(files: &[StackFile]) -> Refusal {
    check_quadlet_files(files).unwrap_err()
}

#[test]
fn names() {
    for good in ["media", "a_b-1", "0"] {
        assert!(stack_name_ok(good), "{good}");
    }
    for bad in ["Media", "-a", "a/b", "..", "", &"a".repeat(41)] {
        assert!(!stack_name_ok(bad), "{bad}");
    }
    assert!(file_name_ok("web.container", StackKind::Quadlet));
    assert!(file_name_ok("ok.env", StackKind::Quadlet));
    for bad in [
        ".container",
        "a..b.container",
        "x/y.container",
        "x.build",
        "x.sh",
    ] {
        assert!(!file_name_ok(bad, StackKind::Quadlet), "{bad}");
    }
    assert!(file_name_ok("compose.yaml", StackKind::Compose));
    assert!(file_name_ok("stack.env", StackKind::Compose));
    assert!(!file_name_ok("web.container", StackKind::Compose));
    // `.env` is the one hidden name, and only for a compose stack.
    assert!(file_name_ok(".env", StackKind::Compose));
    assert!(!file_name_ok(".env", StackKind::Quadlet));
    for bad in [
        ".ENV",
        ".env.local",
        ".app.env",
        "..env",
        ".env/x",
        "../.env",
        "x/.env",
        "x\\.env",
        ".env ",
        ".hidden",
        ".compose.yaml",
    ] {
        assert!(!file_name_ok(bad, StackKind::Compose), "{bad}");
    }
}

const PLAIN_SERVICE: &str = "services:\n  web:\n    image: example.com/web:1\n";

/// A compose stack with this `.env`, checked with and without
/// `stack_powers`.
fn with_env(compose: &str, env: &str) -> [Result<Vec<StackFile>, Refusal>; 2] {
    let files = [file("compose.yaml", compose), file(".env", env)];
    let powers = Limits::new(&[ALLOW_STACK_POWERS.to_string()], &[]);
    [
        check_compose_files(&files),
        super::check_compose_files(&files, &powers),
    ]
}

#[test]
fn a_compose_stack_takes_a_dot_env() {
    let env = "PORT=8080\r\nPASSWORD=\"a b # c\"\n# COMPOSE_FILE=old\nCOMPOSE_PROJECT_NAME=other\nexport COMPOSE_PROFILES=extra\nMY_COMPOSE_DIR=/x\nNOTE=${COMPOSE_PROJECT_NAME}\nDOCKER_DATA=/srv/data\n";
    let compose = format!("{PLAIN_SERVICE}    ports:\n      - \"${{PORT}}:80\"\n");
    for checked in with_env(&compose, env) {
        assert_eq!(checked.unwrap()[1].name, ".env");
    }
}

#[test]
fn a_dot_env_gives_compose_no_settings() {
    for (env, name) in [
        ("COMPOSE_FILE=other.yaml\n", "COMPOSE_FILE"),
        ("A=1\nCOMPOSE_COMPATIBILITY=1\n", "COMPOSE_COMPATIBILITY"),
        (
            "  export COMPOSE_REMOVE_ORPHANS = 1\n",
            "COMPOSE_REMOVE_ORPHANS",
        ),
        ("COMPOSE_PROFILES=a\nCOMPOSE_FILE=x\n", "COMPOSE_FILE"),
        ("COMPOSE_PROFILES_X=a\n", "COMPOSE_PROFILES_X"),
        ("COMPOSE_ENV_FILES: x\n", "COMPOSE_ENV_FILES"),
        (
            "A=\"b\" COMPOSE_PATH_SEPARATOR=;\n",
            "COMPOSE_PATH_SEPARATOR",
        ),
        ("A='b'COMPOSE_FILE=x\n", "COMPOSE_FILE"),
        ("A=\"\n# \" COMPOSE_FILE=x\n", "COMPOSE_FILE"),
    ] {
        for checked in with_env(PLAIN_SERVICE, env) {
            assert_eq!(
                checked.unwrap_err(),
                Refusal::ComposeSetting(name.to_string()),
                "{env}"
            );
        }
    }
    // Compose reads no other env file by itself.
    let other = [
        file("compose.yaml", PLAIN_SERVICE),
        file("app.env", "COMPOSE_FILE=x\n"),
    ];
    assert!(check_compose_files(&other).is_ok());
}

/// A service behind a profile is judged like any other, so a `.env` that
/// turns the profile on brings in nothing unchecked.
#[test]
fn services_with_profiles_are_judged_too() {
    let behind = |extra: &str| {
        format!(
            "{PLAIN_SERVICE}  more:\n    profiles: [extra]\n    image: example.com/more:1\n{extra}"
        )
    };
    let env = "COMPOSE_PROFILES=extra\nV=/etc\n";
    let [without, _] = with_env(&behind("    privileged: true\n"), env);
    assert!(matches!(without, Err(Refusal::Power { .. })));
    for checked in with_env(&behind("    volumes:\n      - \"${V}:/host\"\n"), env) {
        assert!(matches!(checked, Err(Refusal::Power { .. })));
    }
    for checked in with_env(&behind("    build: .\n"), env) {
        assert!(matches!(checked, Err(Refusal::ComposeKey { .. })));
    }
}

#[test]
fn a_dot_env_never_fills_in_what_decides_power() {
    let env = "V=/etc\nP=true\nN=host\n";
    for extra in [
        "    volumes:\n      - \"${V}:/host\"\n",
        "    privileged: ${P}\n",
        "    network_mode: $N\n",
        "    env_file: ${V}/shadow\n",
        "    labels:\n      a: ${P}\n",
        "volumes:\n  data:\n    driver_opts:\n      device: ${V}\n",
    ] {
        for checked in with_env(&format!("{PLAIN_SERVICE}{extra}"), env) {
            assert!(matches!(checked, Err(Refusal::Power { .. })), "{extra}");
        }
    }
}

#[test]
fn host_commands_are_refused() {
    let cases = [
        "[Service]\nExecStartPre=/bin/sh -c x\n",
        "[Unit]\nExecCondition=x\n",
        "[Service]\nUser=root\n",
        "[Container]\nGlobalArgs=--hooks-dir=/x\n",
        "Image=outside-any-section\n",
        "[X-Mine]\nAnything=1\n",
    ];
    for text in cases {
        assert!(
            matches!(refused(&[file("web.container", text)]), Refusal::Key { .. }),
            "{text}"
        );
    }
    for args in ["--runtime=/tmp/x", "--memory=1g --hooks-dir /x"] {
        assert!(
            matches!(
                refused(&[web(&format!("PodmanArgs={args}\n"))]),
                Refusal::PodmanArg { .. }
            ),
            "{args}"
        );
    }
    assert!(check_quadlet_files(&[web("PodmanArgs=--memory=1g\n")]).is_ok());
    // Continued lines are joined before checking.
    assert!(matches!(
        refused(&[web("PodmanArgs=--memory=1g \\\n  --conmon=/x\n")]),
        Refusal::PodmanArg { .. }
    ));
    assert!(matches!(
        refused(&[file(
            "web.container",
            "[Service]\nExecStart\\\nPre=/bin/x\n"
        )]),
        Refusal::Key { .. }
    ));
}

#[test]
fn install_targets_are_limited() {
    assert!(check_quadlet_files(&[web("[Install]\nWantedBy=default.target\n")]).is_ok());
    assert!(matches!(
        refused(&[web("[Install]\nWantedBy=sysinit.target\n")]),
        Refusal::Key { .. }
    ));
}

#[test]
fn denied_names_are_refused() {
    for name in [
        "ghostship.container",
        "Bottleship-web.container",
        "sshd.container",
        "caddy.container",
    ] {
        assert!(
            matches!(
                refused(&[file(name, "[Container]\nImage=example.com/x:1\n")]),
                Refusal::Denied(_)
            ),
            "{name}"
        );
    }
    assert!(matches!(
        refused(&[web("ServiceName=ssh\n")]),
        Refusal::Denied(_)
    ));
}

#[test]
fn a_kube_yaml_needs_its_kube() {
    let yaml = file("app.yaml", "apiVersion: v1\nkind: Pod\n");
    assert!(matches!(
        refused(std::slice::from_ref(&yaml)),
        Refusal::NoYamlOwner(_)
    ));
    let kube = file("app.kube", "[Kube]\nYaml=app.yaml\n");
    // A .kube file needs stack_powers (final check, 2026-12-13).
    let powers = Limits::new(&[ALLOW_STACK_POWERS.to_string()], &[]);
    assert!(super::check_quadlet_files(&[kube, yaml], &powers).is_ok());
}

#[test]
fn limits() {
    let many: Vec<StackFile> = (0..17)
        .map(|n| {
            file(
                &format!("w{n}.container"),
                "[Container]\nImage=example.com/w:1\n",
            )
        })
        .collect();
    assert_eq!(refused(&many), Refusal::TooMany);
    let big = file("web.container", &"#".repeat(33 * 1024));
    assert_eq!(refused(&[big]), Refusal::TooBig("web.container".into()));
    let two = [
        file("a.container", &"#".repeat(21 * 1024)),
        file("b.container", &"#".repeat(21 * 1024)),
    ];
    assert_eq!(refused(&two), Refusal::TooBig(String::new()));
    assert!(matches!(
        refused(&[web("Label=a\u{0}b\n")]),
        Refusal::NotText(_)
    ));
    let written = check_quadlet_files(&[file(
        "web.container",
        "[Container]\r\nImage=example.com/web:1\r\n",
    )])
    .unwrap();
    assert!(!written[0].text.contains('\r'));
}

#[test]
fn protected_images_and_labels_are_refused() {
    assert_eq!(
        refused(&[file(
            "proxy.container",
            "[Container]\nImage=docker.io/library/caddy:2\n"
        )]),
        Refusal::Protected
    );
    assert_eq!(
        refused(&[web("Label=ghostship.protected=yes\n")]),
        Refusal::Protected
    );
}

#[test]
fn build_files_are_refused() {
    assert!(matches!(
        refused(&[file("x.build", "[Build]\n")]),
        Refusal::Build(_)
    ));
}

fn compose(text: &str) -> Result<Vec<StackFile>, Refusal> {
    check_compose_files(&[file("compose.yaml", text)])
}

#[test]
fn compose_build_and_includes_are_refused() {
    let service = |extra: &str| format!("services:\n  web:\n    image: example.com/web:1\n{extra}");
    assert!(compose(&service("")).is_ok());
    for extra in [
        "    build: .\n",
        "    extends: other\n",
        "    env_file: /etc/x\n",
        "    env_file: ../x\n",
        "    env_file:\n      - path: ../x\n",
    ] {
        assert!(
            matches!(compose(&service(extra)), Err(Refusal::ComposeKey { .. })),
            "{extra}"
        );
    }
    assert!(compose(&service("    env_file: .env\n")).is_ok());
    assert!(matches!(
        compose("include:\n  - other.yaml\nservices: {}\n"),
        Err(Refusal::ComposeKey { .. })
    ));
    assert!(matches!(
        compose("services:\n  web:\n    image: caddy:2\n"),
        Err(Refusal::Protected)
    ));
    assert!(matches!(
        compose("services: [\n"),
        Err(Refusal::ComposeKey { .. })
    ));
    // Other names are refused; .env is fine.
    let named = [
        file("compose.yaml", &service("")),
        file("stack.env", "A=1\n"),
    ];
    assert!(check_compose_files(&named).is_ok());
    let wrong = [file("docker-compose.yml", &service(""))];
    assert!(check_compose_files(&wrong).is_err());
    let script = [file("compose.yaml", &service("")), file("run.sh", "x")];
    assert!(check_compose_files(&script).is_err());
}

#[test]
fn clash_with_an_existing_quadlet() {
    let existing = [("web.container".to_string(), "quadlets 0".to_string())];
    assert_eq!(
        clashes(&[web("")], &existing),
        Some(Refusal::Clash("web.container".into(), "quadlets 0".into()))
    );
    assert_eq!(clashes(&[file("db.container", "")], &existing), None);
}

#[test]
fn network_with_pod_is_refused() {
    // A .pod or .network named is one of the stack's own files.
    let own = || {
        [
            file("x.network", "[Network]\n"),
            file("media.pod", "[Pod]\n"),
        ]
    };
    for network in ["Network=x.network\n", "Network=bridge\n"] {
        let mut files = vec![web(&format!("Pod=media.pod\n{network}"))];
        files.extend(own());
        assert!(matches!(refused(&files), Refusal::NetworkWithPod(_)));
    }
    let pod = file("media.pod", "[Pod]\nNetwork=x.network\n");
    let x = file("x.network", "[Network]\n");
    assert!(check_quadlet_files(&[web("Pod=media.pod\n"), pod, x]).is_ok());
}

#[test]
fn memory_key_is_refused_with_the_podmanargs_hint() {
    let refusal = refused(&[web("Memory=512m\n")]);
    assert!(matches!(refusal, Refusal::MemoryKey(_)));
    assert!(refusal.words().contains("PodmanArgs=--memory="));
    assert!(check_quadlet_files(&[web("PodmanArgs=--memory=512m\n")]).is_ok());
}

#[test]
fn converter_podman_args_pass() {
    for arg in [
        "--memory=1g",
        "--cpus=1.5",
        "--cpu-shares=512",
        "--memory-reservation=256m",
        "--platform=linux/amd64",
    ] {
        assert!(
            check_quadlet_files(&[web(&format!("PodmanArgs={arg}\n"))]).is_ok(),
            "{arg}"
        );
    }
    // These reach the host: only with stack_powers.
    let powers = Limits::new(&[ALLOW_STACK_POWERS.to_string()], &[]);
    for arg in [
        "--security-opt=label=disable",
        "--privileged",
        "--pid=host",
        "--ipc=host",
    ] {
        let file = [web(&format!("PodmanArgs={arg}\n"))];
        assert!(
            matches!(check_quadlet_files(&file), Err(Refusal::Power { .. })),
            "{arg}"
        );
        assert!(super::check_quadlet_files(&file, &powers).is_ok(), "{arg}");
    }
    for arg in ["--runtime=x", "--root=/x", "--storage-opt=x"] {
        assert!(check_quadlet_files(&[web(&format!("PodmanArgs={arg}\n"))]).is_err());
    }
}

#[test]
fn every_refusal_has_words() {
    let all = [
        Refusal::BadName("a".into()),
        Refusal::BadKind("a".into()),
        Refusal::TooBig(String::new()),
        Refusal::TooBig("a".into()),
        Refusal::NotText("a".into()),
        Refusal::Denied("a".into()),
        Refusal::Clash("a".into(), "b".into()),
        Refusal::Key {
            file: "a".into(),
            section: "Service".into(),
            key: "User".into(),
        },
        Refusal::PodmanArg {
            file: "a".into(),
            arg: "--root".into(),
        },
        Refusal::Build("a".into()),
        Refusal::Protected,
        Refusal::TooMany,
        Refusal::NoYamlOwner("a".into()),
        Refusal::ComposeKey {
            file: "a".into(),
            key: "build".into(),
        },
        Refusal::NetworkWithPod("a".into()),
        Refusal::MemoryKey("a".into()),
    ];
    for refusal in all {
        let words = refusal.words();
        assert!(!words.is_empty() && !words.contains('\u{2014}'), "{words}");
    }
}

#[test]
fn the_machines_own_names_are_kept() {
    for name in [
        "bottleship",
        "caddy",
        "caddy-proxy",
        "docker",
        "podman",
        "ghostship",
        "systemd-x",
        "sshd",
        "dbus",
    ] {
        assert!(stack_name_reserved(name), "{name}");
    }
    for name in ["media", "vault", "blog", "t12app"] {
        assert!(!stack_name_reserved(name), "{name}");
    }
}

#[test]
fn names_overlap_when_one_extends_the_other() {
    assert!(names_overlap("media", "media"));
    assert!(names_overlap("media", "media-db"));
    assert!(names_overlap("media_db", "media"));
    assert!(!names_overlap("media", "mediaserver"));
    assert!(!names_overlap("home", "homepage"));
    assert!(!names_overlap("blog", "vault"));
}
