#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;

fn one(compose: &str) -> Converted {
    convert("media", "media", compose, None, true, false)
}

fn file<'a>(converted: &'a Converted, name: &str) -> &'a str {
    &converted
        .files
        .iter()
        .find(|file| file.name == name)
        .unwrap_or_else(|| panic!("{name} missing: {converted:?}"))
        .text
}

fn web(converted: &Converted) -> &str {
    file(converted, "web.container")
}

#[test]
fn image_names_get_their_registry() {
    assert_eq!(full_image("nginx"), "docker.io/library/nginx");
    assert_eq!(full_image("user/app"), "docker.io/user/app");
    assert_eq!(full_image("ghcr.io/x/y:1"), "ghcr.io/x/y:1");
    assert_eq!(full_image("localhost/app"), "localhost/app");
    let converted = one("services:\n  web:\n    image: nginx:1.27\n");
    assert!(
        web(&converted).contains("Image=docker.io/library/nginx:1.27"),
        "{converted:?}"
    );
    assert!(
        converted
            .notes
            .iter()
            .any(|note| note.contains("full name"))
    );
}

#[test]
fn every_file_starts_with_the_header_and_installs() {
    let converted = one("services:\n  web:\n    image: nginx\n");
    for file in &converted.files {
        assert!(
            file.text
                .starts_with("# Made by Bottleship from media's compose file."),
            "{}",
            file.text
        );
    }
    assert!(web(&converted).contains("WantedBy=default.target"));
    let rootful = convert(
        "media",
        "media",
        "services:\n  web:\n    image: nginx\n",
        None,
        false,
        false,
    );
    assert!(web(&rootful).contains("WantedBy=multi-user.target"));
    assert!(web(&converted).contains("Description=web (from media)"));
    assert!(web(&converted).contains("Network=media.network"));
    assert!(file(&converted, "media.network").contains("NetworkName=media_default"));
}

#[test]
fn container_name_is_kept() {
    let converted = one("services:\n  web:\n    image: nginx\n    container_name: front\n");
    assert!(web(&converted).contains("ContainerName=front"));
    let plain = one("services:\n  web:\n    image: nginx\n");
    assert!(web(&plain).contains("ContainerName=web"));
}

#[test]
fn ports_short_and_long() {
    let converted = one(
        "services:\n  web:\n    image: nginx\n    ports:\n      - \"8080:80\"\n      - \"127.0.0.1:53:53/udp\"\n      - target: 443\n        published: 8443\n        host_ip: 10.0.0.5\n        protocol: tcp\n",
    );
    let text = web(&converted);
    assert!(text.contains("PublishPort=8080:80"), "{text}");
    assert!(text.contains("PublishPort=127.0.0.1:53:53/udp"), "{text}");
    assert!(text.contains("PublishPort=10.0.0.5:8443:443"), "{text}");
}

#[test]
fn named_volumes_keep_their_data_name() {
    let converted = one(
        "services:\n  web:\n    image: nginx\n    volumes:\n      - data:/data\n      - /srv/a:/a:ro\nvolumes:\n  data: {}\n",
    );
    let text = web(&converted);
    assert!(text.contains("Volume=media-data.volume:/data"), "{text}");
    assert!(text.contains("Volume=/srv/a:/a:ro"), "{text}");
    assert!(file(&converted, "media-data.volume").contains("VolumeName=media_data"));
}

#[test]
fn long_bind_keeps_its_selinux_label() {
    let converted = one(
        "services:\n  web:\n    image: nginx\n    volumes:\n      - type: bind\n        source: /srv/a\n        target: /a\n        bind:\n          selinux: z\n",
    );
    assert!(
        web(&converted).contains("Volume=/srv/a:/a:z"),
        "{converted:?}"
    );
}

#[test]
fn relative_binds_are_refused() {
    for source in ["./a", "~/a"] {
        let converted = one(&format!(
            "services:\n  web:\n    image: nginx\n    volumes:\n      - {source}:/a\n"
        ));
        assert!(converted.files.is_empty());
        assert!(
            converted.refused.iter().any(
                |why| why.contains("inside the quadlet folder") && why.contains("/srv/media/a")
            ),
            "{converted:?}"
        );
    }
}

#[test]
fn environment_is_quoted() {
    let converted = one(
        "services:\n  web:\n    image: nginx\n    environment:\n      PLAIN: one\n      SPACED: two words\n      QUOTED: say \"hi\"\n",
    );
    let text = web(&converted);
    assert!(text.contains("Environment=PLAIN=one"), "{text}");
    assert!(text.contains("Environment=\"SPACED=two words\""), "{text}");
    assert!(
        text.contains("Environment=\"QUOTED=say \\\"hi\\\"\""),
        "{text}"
    );
    let list =
        one("services:\n  web:\n    image: nginx\n    environment:\n      - TZ=Europe/London\n");
    assert!(web(&list).contains("Environment=TZ=Europe/London"));
}

#[test]
fn variables_come_from_env() {
    let compose = "services:\n  web:\n    image: nginx:${TAG}\n    environment:\n      PORT: ${PORT:-8080}\n      PRICE: $$5\n";
    let converted = convert("media", "media", compose, Some("TAG=1.27\n"), true, false);
    let text = web(&converted);
    assert!(
        text.contains("Image=docker.io/library/nginx:1.27"),
        "{text}"
    );
    assert!(text.contains("Environment=PORT=8080"), "{text}");
    assert!(text.contains("Environment=PRICE=$5"), "{text}");
    let unset = one("services:\n  web:\n    image: nginx:${TAG}\n");
    assert!(
        unset
            .refused
            .iter()
            .any(|why| why == "TAG isn't set in the project's .env and has no default."),
        "{unset:?}"
    );
}

#[test]
fn a_name_may_have_the_long_s_as_in_compose() {
    let env = BTreeMap::from([("a\u{17f}".to_string(), "x".to_string())]);
    let mut unset = Vec::new();
    assert_eq!(fill("$a\u{17f} $a\u{e9}", &env, &mut unset), "x \u{e9}");
    assert_eq!(unset, ["a"]);
}

#[test]
fn dot_env_is_carried_into_the_stack() {
    let converted = convert(
        "media",
        "books",
        "services:\n  web:\n    image: nginx\n    env_file: .env\n",
        Some("API_KEY=abc\n"),
        true,
        false,
    );
    assert!(
        web(&converted).contains("EnvironmentFile=./books.env"),
        "{converted:?}"
    );
    assert_eq!(file(&converted, "books.env"), "API_KEY=abc\n");
    let other = one("services:\n  web:\n    image: nginx\n    env_file: app.env\n");
    assert!(
        other
            .refused
            .iter()
            .any(|why| why.contains("Give app.env's full host path")),
        "{other:?}"
    );
    let absolute = one("services:\n  web:\n    image: nginx\n    env_file: /srv/app.env\n");
    assert!(web(&absolute).contains("EnvironmentFile=/srv/app.env"));
}

#[test]
fn restart_words() {
    for (policy, line) in [
        ("always", Some("Restart=always")),
        ("unless-stopped", Some("Restart=always")),
        ("on-failure", Some("Restart=on-failure")),
        ("\"no\"", None),
    ] {
        let converted = one(&format!(
            "services:\n  web:\n    image: nginx\n    restart: {policy}\n"
        ));
        match line {
            Some(line) => assert!(web(&converted).contains(line), "{policy}"),
            None => assert!(!web(&converted).contains("Restart="), "{policy}"),
        }
    }
}

#[test]
fn healthcheck_forms() {
    let converted = one(
        "services:\n  web:\n    image: nginx\n    healthcheck:\n      test: [\"CMD\", \"curl\", \"-f\", \"http://localhost\"]\n      interval: 30s\n      timeout: 5s\n      retries: 3\n      start_period: 10s\n",
    );
    let text = web(&converted);
    assert!(
        text.contains("HealthCmd=curl -f http://localhost"),
        "{text}"
    );
    assert!(
        text.contains("HealthInterval=30s") && text.contains("HealthTimeout=5s"),
        "{text}"
    );
    assert!(
        text.contains("HealthRetries=3") && text.contains("HealthStartPeriod=10s"),
        "{text}"
    );
    let shell = one(
        "services:\n  web:\n    image: nginx\n    healthcheck:\n      test: [\"CMD-SHELL\", \"curl -f http://localhost || exit 1\"]\n",
    );
    assert!(web(&shell).contains("HealthCmd=curl -f http://localhost || exit 1"));
    let none =
        one("services:\n  web:\n    image: nginx\n    healthcheck:\n      test: [\"NONE\"]\n");
    assert!(web(&none).contains("HealthCmd=none"));
}

#[test]
fn depends_on_becomes_requires_after() {
    let converted = one(
        "services:\n  db:\n    image: postgres\n  web:\n    image: nginx\n    depends_on: [db]\n",
    );
    let text = web(&converted);
    assert!(
        text.contains("Requires=db.service") && text.contains("After=db.service"),
        "{text}"
    );
}

#[test]
fn healthy_dependency_uses_notify_healthy() {
    let converted = one(
        "services:\n  db:\n    image: postgres\n    healthcheck:\n      test: [\"CMD\", \"pg_isready\"]\n  web:\n    image: nginx\n    depends_on:\n      db:\n        condition: service_healthy\n",
    );
    assert!(
        file(&converted, "db.container").contains("Notify=healthy"),
        "{converted:?}"
    );
    assert!(web(&converted).contains("Requires=db.service"));
}

#[test]
fn dependency_without_healthcheck_is_refused() {
    let converted = one(
        "services:\n  db:\n    image: postgres\n  web:\n    image: nginx\n    depends_on:\n      db:\n        condition: service_healthy\n",
    );
    assert!(
        converted
            .refused
            .iter()
            .any(|why| why == "db has no health check, so 'wait until healthy' can't be kept."),
        "{converted:?}"
    );
}

#[test]
fn build_is_refused() {
    let converted = one("services:\n  web:\n    build: .\n    image: example.com/web\n");
    assert!(converted.files.is_empty());
    assert!(
        converted
            .refused
            .iter()
            .any(|why| why.contains("Bottleship never builds images")),
        "{converted:?}"
    );
}

#[test]
fn unknown_keys_are_refused() {
    let converted = one("services:\n  web:\n    image: nginx\n    frobnicate: yes\n");
    assert!(
        converted
            .refused
            .iter()
            .any(|why| why.contains("frobnicate (not known")),
        "{converted:?}"
    );
    let ignored = one("version: \"3.8\"\nservices:\n  web:\n    image: nginx\n    tty: true\n");
    assert!(ignored.refused.is_empty(), "{ignored:?}");
    assert_eq!(
        ignored
            .notes
            .iter()
            .filter(|note| note.contains("left out"))
            .count(),
        2
    );
}

#[test]
fn runtime_and_deploy_stay_refused() {
    let runtime = one("services:\n  web:\n    image: nginx\n    runtime: nvidia\n");
    assert!(
        runtime.refused.iter().any(|why| why == "web: runtime"),
        "{runtime:?}"
    );
    let deploy = one("services:\n  web:\n    image: nginx\n    deploy:\n      replicas: 2\n");
    assert!(
        deploy.refused.iter().any(|why| why == "web: deploy"),
        "{deploy:?}"
    );
    let memory = one(
        "services:\n  web:\n    image: nginx\n    deploy:\n      resources:\n        limits:\n          memory: 512m\n",
    );
    assert!(
        web(&memory).contains("PodmanArgs=--memory=512m"),
        "{memory:?}"
    );
}

#[test]
fn stop_and_init_keys_map() {
    let converted = one(
        "services:\n  web:\n    image: nginx\n    stop_grace_period: 1m30s\n    stop_signal: SIGINT\n    init: true\n    group_add: [video]\n    expose: [\"9000\"]\n",
    );
    let text = web(&converted);
    for line in [
        "StopTimeout=90",
        "StopSignal=SIGINT",
        "RunInit=true",
        "GroupAdd=video",
        "ExposeHostPort=9000",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
    assert_eq!(seconds("500ms"), Some(1));
    assert_eq!(seconds("2h"), Some(7200));
    assert_eq!(seconds("soon"), None);
}

#[test]
fn limits_go_to_podman_args() {
    let converted = one(
        "services:\n  web:\n    image: nginx\n    cpus: 1.5\n    cpu_shares: 512\n    mem_reservation: 256m\n    platform: linux/amd64\n    mem_limit: 1g\n",
    );
    let text = web(&converted);
    for line in [
        "--cpus=1.5",
        "--cpu-shares=512",
        "--memory-reservation=256m",
        "--platform=linux/amd64",
        "--memory=1g",
    ] {
        assert!(
            text.contains(&format!("PodmanArgs={line}")),
            "{line}: {text}"
        );
    }
    assert!(!text.contains("Memory="), "{text}");
}

#[test]
fn service_network_mode_joins_that_container() {
    let converted = one(
        "services:\n  vpn:\n    image: example.com/vpn\n  web:\n    image: nginx\n    network_mode: service:vpn\n",
    );
    let text = web(&converted);
    assert!(
        text.contains("Network=vpn.container") && text.contains("Requires=vpn.service"),
        "{text}"
    );
    assert!(!text.contains("Network=media.network"), "{text}");
    let other = one("services:\n  web:\n    image: nginx\n    network_mode: service:elsewhere\n");
    assert!(!other.refused.is_empty());
}

#[test]
fn host_pid_and_ipc_are_powers() {
    let converted = one("services:\n  web:\n    image: nginx\n    pid: host\n    ipc: host\n");
    let found = super::super::review::powers(&StackFile {
        name: "web.container".into(),
        text: web(&converted).to_string(),
    });
    assert!(
        found.contains(&super::super::review::Power::HostPid),
        "{found:?}"
    );
    assert!(
        found.contains(&super::super::review::Power::HostIpc),
        "{found:?}"
    );
}

#[test]
fn userns_keep_id_only_rootless() {
    let compose = "services:\n  web:\n    image: nginx\n    userns_mode: keep-id\n";
    assert!(web(&convert("media", "media", compose, None, true, false)).contains("UserNS=keep-id"));
    assert!(
        !convert("media", "media", compose, None, false, false)
            .refused
            .is_empty()
    );
}

#[test]
fn auto_update_marks_every_container() {
    let converted = convert(
        "media",
        "media",
        "services:\n  a:\n    image: nginx\n  b:\n    image: redis\n",
        None,
        true,
        true,
    );
    for name in ["a.container", "b.container"] {
        assert!(
            file(&converted, name).contains("AutoUpdate=registry"),
            "{name}"
        );
    }
}

#[test]
fn every_converted_file_passes_the_checks() {
    // A Paperless-style project, invented.
    let compose = r#"
services:
  broker:
    image: docker.io/library/redis:7
    restart: unless-stopped
    volumes:
      - redisdata:/data
  db:
    image: docker.io/library/postgres:16
    restart: unless-stopped
    volumes:
      - pgdata:/var/lib/postgresql/data
    environment:
      POSTGRES_DB: paperless
      POSTGRES_USER: paperless
      POSTGRES_PASSWORD: ${DB_PASSWORD}
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U paperless"]
      interval: 10s
  webserver:
    image: ghcr.io/paperless-ngx/paperless-ngx:2
    restart: unless-stopped
    depends_on:
      db:
        condition: service_healthy
      broker:
        condition: service_started
    ports:
      - "8000:8000"
    volumes:
      - data:/usr/src/paperless/data
      - /srv/paperless/consume:/usr/src/paperless/consume
    env_file: .env
    environment:
      PAPERLESS_REDIS: redis://broker:6379
volumes:
  data:
  pgdata:
  redisdata:
"#;
    let converted = convert(
        "paperless",
        "paperless",
        compose,
        Some("DB_PASSWORD=invented-only\n"),
        true,
        true,
    );
    assert!(converted.refused.is_empty(), "{converted:?}");
    let checked = ghostship_proto::stacks::check::check_quadlet_files(
        &converted.files,
        // The machine lets stacks mount /srv/paperless.
        &ghostship_proto::stacks::powers::Limits::new(&[], &["/srv/paperless".to_string()])
            .for_stack("paperless"),
    );
    assert!(
        checked.is_ok(),
        "{:?}: {converted:?}",
        checked.err().map(|refused| refused.words())
    );
    assert!(file(&converted, "db.container").contains("Notify=healthy"));
}

#[test]
fn percent_signs_are_kept_as_written() {
    // systemd reads `%` as a specifier (`%p`, `%h`…): every value is
    // written with `%%` so it reaches the container as typed.
    let converted = one(
        "services:\n  web:\n    image: nginx\n    environment:\n      RATE: \"50%\"\n      WHO: \"%p\"\n    command: date +%s\n",
    );
    let text = web(&converted);
    assert!(text.contains("RATE=50%%"), "{text}");
    assert!(text.contains("WHO=%%p"), "{text}");
    assert!(text.contains("+%%s"), "{text}");
    assert!(!text.contains("=%p"), "{text}");
    let checked = ghostship_proto::stacks::check::check_quadlet_files(
        &converted.files,
        &ghostship_proto::stacks::powers::Limits::default(),
    );
    assert!(
        checked.is_ok(),
        "{:?}",
        checked.err().map(|refused| refused.words())
    );
}
