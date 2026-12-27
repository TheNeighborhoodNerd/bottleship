#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;
use crate::stacks::StackFile;
use crate::stacks::check::{Refusal, check_compose_files, check_quadlet_files};

fn file(name: &str, text: &str) -> StackFile {
    StackFile {
        name: name.into(),
        text: text.into(),
    }
}

fn container(lines: &str) -> StackFile {
    file(
        "web.container",
        &format!("[Container]\nImage=docker.io/library/nginx:1.27\n{lines}"),
    )
}

fn compose(service: &str) -> StackFile {
    file(
        "compose.yaml",
        &format!("services:\n  web:\n    image: docker.io/library/nginx:1.27\n{service}"),
    )
}

fn roots() -> Limits {
    Limits::new(&[], &["/srv/media".to_string()])
}

fn powers() -> Limits {
    Limits::new(&[ALLOW_STACK_POWERS.to_string()], &[])
}

fn is_power(result: Result<Vec<StackFile>, Refusal>) -> bool {
    matches!(result, Err(Refusal::Power { .. }))
}

#[test]
fn quadlet_powers_are_refused_without_the_word() {
    for line in [
        "Volume=/:/host\n",
        "Volume=/etc:/etc:ro\n",
        "Volume=/run/podman/podman.sock:/var/run/docker.sock\n",
        "Volume=/srv/media/../../etc:/x\n",
        "Volume=../outside:/x\n",
        "Volume=%h/secrets:/x\n",
        "Mount=type=bind,source=/root,target=/x\n",
        "Mount=type=devpts,target=/dev/pts\n",
        "AddCapability=SYS_ADMIN\n",
        "AddDevice=/dev/sda\n",
        "Network=host\n",
        "PodmanArgs=--privileged\n",
        "PodmanArgs=--memory=1g --volume /:/host\n",
        "PodmanArgs=--security-opt=label=disable\n",
        "SecurityLabelDisable=true\n",
        "SeccompProfile=unconfined\n",
        "UserNS=host\n",
        "User=root\n",
        "User=0:0\n",
        "EnvironmentFile=/etc/shadow\n",
        "Unmask=ALL\n",
    ] {
        assert!(
            is_power(check_quadlet_files(&[container(line)], &roots())),
            "{line}"
        );
        assert!(
            check_quadlet_files(&[container(line)], &powers()).is_ok(),
            "{line} with stack_powers"
        );
    }
}

#[test]
fn ordinary_quadlet_lines_pass() {
    for line in [
        "Volume=/srv/media/films:/films:ro,z\n",
        "Volume=/srv/media:/media\n",
        "Mount=type=bind,source=/srv/media/tv,target=/tv\n",
        "PublishPort=8080:80\n",
        "PodmanArgs=--memory=512m --cpus=1.5\n",
        "EnvironmentFile=web.env\n",
        "User=1000:1000\n",
    ] {
        assert!(
            check_quadlet_files(&[container(line)], &roots()).is_ok(),
            "{line}"
        );
    }
}

#[test]
fn a_volume_file_device_is_a_bind() {
    let bound = file(
        "media.volume",
        "[Volume]\nType=bind\nDevice=/etc\nOptions=bind\n",
    );
    assert!(is_power(check_quadlet_files(&[bound], &roots())));
    let inside = file(
        "media.volume",
        "[Volume]\nDevice=/srv/media/music\nOptions=bind\n",
    );
    assert!(check_quadlet_files(&[inside], &roots()).is_ok());
}

#[test]
fn kube_yaml_is_checked() {
    let kube = file("app.kube", "[Kube]\nYaml=app.yaml\n");
    for yaml in [
        "spec:\n  hostNetwork: true\n",
        "spec:\n  volumes:\n    - name: root\n      hostPath:\n        path: /\n",
        "spec:\n  containers:\n    - name: a\n      securityContext:\n        privileged: true\n",
        "spec:\n  containers:\n    - name: a\n      securityContext:\n        capabilities:\n          add: [SYS_ADMIN]\n",
        "metadata:\n  annotations:\n    io.podman.annotations.privileged/a: \"true\"\n",
        "base: &b\n  hostPID: true\nspec:\n  <<: *b\n",
    ] {
        // The YAML checks stay for the preview of a machine with powers.
        assert!(kube_power(yaml, &roots()).is_some(), "{yaml}");
        let result = check_quadlet_files(&[kube.clone(), file("app.yaml", yaml)], &roots());
        assert!(matches!(result, Err(Refusal::Power { .. })), "{yaml}");
    }
    let fine = "spec:\n  volumes:\n    - name: m\n      hostPath:\n        path: /srv/media/x\n";
    assert!(kube_power(fine, &roots()).is_none());
    // Without stack_powers a .kube file is refused whatever its YAML.
    assert!(is_power(check_quadlet_files(
        &[kube.clone(), file("app.yaml", fine)],
        &roots()
    )));
    let outside = file("app.kube", "[Kube]\nYaml=/srv/other/app.yaml\n");
    assert!(is_power(check_quadlet_files(&[outside], &roots())));
}

#[test]
fn compose_powers_are_refused_without_the_word() {
    for service in [
        "    privileged: true\n",
        "    cap_add: [NET_ADMIN]\n",
        "    devices: [\"/dev/sda:/dev/sda\"]\n",
        "    network_mode: host\n",
        "    pid: host\n",
        "    ipc: host\n",
        "    userns_mode: host\n",
        "    security_opt: [\"seccomp:unconfined\"]\n",
        "    user: root\n",
        "    user: \"0:0\"\n",
        "    volumes_from: [other]\n",
        "    volumes:\n      - /:/host\n",
        "    volumes:\n      - /var/run/docker.sock:/var/run/docker.sock\n",
        "    volumes:\n      - /var/lib/docker:/d\n",
        "    volumes:\n      - ../../etc:/x\n",
        "    volumes:\n      - type: bind\n        source: /home\n        target: /h\n",
    ] {
        assert!(
            is_power(check_compose_files(&[compose(service)], &roots())),
            "{service}"
        );
        assert!(
            check_compose_files(&[compose(service)], &powers()).is_ok(),
            "{service} with stack_powers"
        );
    }
}

#[test]
fn ordinary_compose_passes() {
    for service in [
        "    ports: [\"8080:80\"]\n",
        "    volumes:\n      - ./data:/data\n      - /srv/media/films:/films:ro\n      - cache:/cache\n",
        "    security_opt: [\"no-new-privileges:true\"]\n",
        "    user: \"1000:1000\"\n",
        "    environment:\n      GREETING: \"${GREETING:-hello}\"\n",
    ] {
        let result = check_compose_files(&[compose(service)], &roots());
        assert!(result.is_ok(), "{service}: {result:?}");
    }
}

#[test]
fn top_level_volumes_that_bind_the_host_are_powers() {
    let text = "services:\n  web:\n    image: docker.io/library/nginx:1.27\n    volumes: [\"etc:/x\"]\nvolumes:\n  etc:\n    driver_opts:\n      type: none\n      o: bind\n      device: /etc\n";
    assert!(is_power(check_compose_files(
        &[file("compose.yaml", text)],
        &roots()
    )));
    let fine = text.replace("/etc", "/srv/media/etc-copy");
    assert!(check_compose_files(&[file("compose.yaml", &fine)], &roots()).is_ok());
}

#[test]
fn yaml_tricks_are_refused_even_with_powers() {
    for text in [
        "x-base: &base\n  image: docker.io/library/nginx:1.27\nservices:\n  web: *base\n",
        "x-base: &base\n  privileged: true\nservices:\n  web:\n    <<: *base\n    image: docker.io/library/nginx:1.27\n",
        "services:\n  web:\n    image: !!str docker.io/library/nginx:1.27\n",
    ] {
        let result = check_compose_files(&[file("compose.yaml", text)], &powers());
        assert!(
            matches!(result, Err(Refusal::YamlTrick { .. })),
            "{text}: {result:?}"
        );
    }
}

#[test]
fn interpolation_in_deciding_keys_is_refused() {
    for service in [
        "    privileged: ${PRIVILEGED}\n",
        "    network_mode: \"${MODE}\"\n",
        "    volumes:\n      - ${HOST_DIR}:/data\n",
        "    labels:\n      ghostship.protected: \"${P}\"\n",
    ] {
        assert!(
            is_power(check_compose_files(&[compose(service)], &powers())),
            "{service}"
        );
    }
    let image = file(
        "compose.yaml",
        "services:\n  web:\n    image: docker.io/library/nginx:${TAG}\n",
    );
    assert!(is_power(check_compose_files(&[image], &roots())));
    // `$$` is a plain dollar sign.
    assert!(!interpolates("price: $$5"));
    assert!(interpolates("${A}"));
    assert!(interpolates("$HOME/x"));
    // The long s and the kelvin sign are letters of a name to compose.
    assert!(interpolates("$\u{17f}ECRET"));
    assert!(interpolates("$\u{212a}EY"));
}

#[test]
fn hidden_characters_are_refused() {
    for hidden in ['\u{202E}', '\u{200B}', '\u{2028}', '\u{FEFF}', '\u{2066}'] {
        let text = format!("[Container]\nImage=docker.io/library/nginx:1.27{hidden}\n");
        assert!(matches!(
            check_quadlet_files(&[file("web.container", &text)], &powers()),
            Err(Refusal::Hidden(_))
        ));
        let text = format!("services:\n  web:\n    image: a{hidden}\n");
        assert!(matches!(
            check_compose_files(&[file("compose.yaml", &text)], &powers()),
            Err(Refusal::Hidden(_))
        ));
    }
}

#[test]
fn comments_that_continue_are_refused() {
    for text in [
        "[Container]\n# a note \\\nImage=docker.io/library/nginx:1.27\n",
        "[Container]\nImage=docker.io/library/nginx:1.27 \\\n# hidden\nNetwork=host\n",
    ] {
        assert!(
            matches!(
                check_quadlet_files(&[file("web.container", text)], &powers()),
                Err(Refusal::CommentContinues(_))
            ),
            "{text}"
        );
    }
}

#[test]
fn service_names_must_be_plain() {
    for name in ["../ssh", "ssh service", "a/b", ""] {
        let text = format!("[Container]\nImage=docker.io/library/nginx:1.27\nServiceName={name}\n");
        assert!(
            check_quadlet_files(&[file("web.container", &text)], &powers()).is_err(),
            "{name}"
        );
    }
}

#[test]
fn paths_are_made_plain() {
    assert_eq!(
        normalise("/srv//media/./x/").as_deref(),
        Some("/srv/media/x")
    );
    assert_eq!(normalise("/srv/media/../x").as_deref(), Some("/srv/x"));
    assert_eq!(normalise("/.."), None);
    assert_eq!(normalise("../x"), None);
    assert_eq!(normalise("./data/../logs").as_deref(), Some("logs"));
    assert_eq!(normalise("~/x"), None);
    assert!(!bind_ok("/srv/media-other", &roots()));
    assert!(bind_ok("/srv/media", &roots()));
}

#[test]
fn bind_roots_never_reach_the_system() {
    for root in [
        "/",
        "/etc",
        "/etc/x",
        "/home",
        "/home/sam",
        "/var/lib",
        "/var/lib/docker/x",
        "/var/lib/containers",
        "/run",
        "/run/user/1000",
        "/root/x",
        "/srv/../etc",
        "relative",
    ] {
        assert!(!bind_root_ok(root), "{root}");
    }
    for root in [
        "/srv/media",
        "/home/sam/media",
        "/mnt/disk1",
        "/var/lib/apps",
        "/srv",
    ] {
        assert!(bind_root_ok(root), "{root}");
    }
    // Refused roots are dropped from the limits.
    let limits = Limits::new(&[], &["/etc".to_string(), "/srv/media".to_string()]);
    assert_eq!(limits.bind_roots, ["/srv/media"]);
}

// Re-review (2026-12-13), H1 and H2: the stack's own folder and dot paths.

#[test]
fn a_quadlet_never_mounts_its_own_folder_or_a_dot_path() {
    for line in [
        "Volume=./data:/data:Z\n",
        "Volume=.:/w\n",
        "Volume=./:/w\n",
        "Volume=..:/mnt\n",
        "Volume=.x:/y\n",
        "Volume=%h/notes:/notes\n",
        "Mount=type=bind,source=./data,target=/data\n",
    ] {
        assert!(
            is_power(check_quadlet_files(&[container(line)], &roots())),
            "{line}"
        );
    }
}

#[test]
fn a_compose_bind_is_a_subfolder_never_the_folder_or_its_files() {
    for volume in [
        "      - .:/w\n",
        "      - ./:/w\n",
        "      - ..:/mnt\n",
        "      - .x:/y\n",
        "      - ./compose.yaml:/c\n",
        "      - ./.env:/e\n",
        "      - ./data/../compose.yaml:/c\n",
        "      - type: bind\n        source: .\n        target: /w\n",
    ] {
        let text = format!("    volumes:\n{volume}");
        assert!(
            is_power(check_compose_files(&[compose(&text)], &roots())),
            "{volume}"
        );
    }
    let fine = compose("    volumes:\n      - ./data:/data\n      - ./config/app:/config\n");
    assert!(check_compose_files(&[fine], &roots()).is_ok());
}

// M3: Mount= reads one way only.

#[test]
fn a_mount_line_with_tricks_is_refused() {
    for line in [
        "Mount=type=bind,source=/srv/media/a,source=/,target=/x\n",
        "Mount=type=bind,src=/srv/media/a,source=/,target=/x\n",
        "Mount=type=bind,\"source=/\",target=/x\n",
        "Mount=type=bind,source=/srv/media/a,target=/x,made-up=1\n",
    ] {
        assert!(
            is_power(check_quadlet_files(&[container(line)], &roots())),
            "{line}"
        );
    }
    let fine = container("Mount=type=bind,source=/srv/media/a,destination=/a,ro=true\n");
    assert!(check_quadlet_files(&[fine], &roots()).is_ok());
}

// M4: PodmanArgs.

#[test]
fn podman_args_log_opt_and_quotes_are_refused() {
    for line in [
        "PodmanArgs=--log-opt=path=/etc/cron.d/x\n",
        "PodmanArgs=\"--memory=1g\"\n",
        "PodmanArgs='--memory=1g'\n",
        "PodmanArgs=--memory=1g\\x20--privileged\n",
    ] {
        assert!(
            is_power(check_quadlet_files(&[container(line)], &roots())),
            "{line}"
        );
    }
    assert!(
        check_quadlet_files(&[container("PodmanArgs=--memory=1g --cpus=2\n")], &roots()).is_ok()
    );
}

// M5: a volume's device.

#[test]
fn a_volume_device_is_a_real_folder_inside_a_root() {
    for text in [
        "[Volume]\nDevice=%h/x\nOptions=bind\n",
        "[Volume]\nDevice=../..\nOptions=bind\n",
        "[Volume]\nDevice=etc\nType=none\nOptions=bind\n",
        "[Volume]\nDevice=/dev/sdb1\nType=ext4\n",
        "[Volume]\nDevice=/srv/media/a\nOptions=rbind\nOptions=ro\n",
    ] {
        assert!(
            is_power(check_quadlet_files(&[file("data.volume", text)], &roots())),
            "{text}"
        );
    }
    for text in [
        "[Volume]\nDevice=/srv/media/music\nOptions=rbind\n",
        "[Volume]\nDevice=tmpfs\nType=tmpfs\n",
        "[Volume]\nDevice=:/exports/films\nType=nfs\nOptions=addr=192.0.2.10\n",
        "[Volume]\n",
    ] {
        assert!(
            check_quadlet_files(&[file("data.volume", text)], &roots()).is_ok(),
            "{text}"
        );
    }
    for opts in [
        "      type: none\n      o: bind\n      device: etc\n",
        "      o: bind\n      device: /etc\n",
        "      type: ext4\n      device: /dev/sdb1\n",
    ] {
        let text = format!(
            "services:\n  web:\n    image: docker.io/library/nginx:1.27\nvolumes:\n  data:\n    driver_opts:\n{opts}"
        );
        assert!(
            is_power(check_compose_files(
                &[file("compose.yaml", &text)],
                &roots()
            )),
            "{opts}"
        );
    }
    let inside = "services:\n  web:\n    image: docker.io/library/nginx:1.27\nvolumes:\n  data:\n    driver_opts:\n      type: none\n      o: bind\n      device: /srv/media/films\n";
    assert!(check_compose_files(&[file("compose.yaml", inside)], &roots()).is_ok());
}

// M6: the host's network by another name.

#[test]
fn an_external_or_host_network_is_refused() {
    for top in [
        "networks:\n  h:\n    external: true\n    name: host\n",
        "networks:\n  h:\n    external: true\n",
        "networks:\n  h:\n    name: host\n",
        "networks:\n  host: {}\n",
        "networks:\n  h:\n    driver: made-up-plugin\n",
    ] {
        let text = format!(
            "services:\n  web:\n    image: docker.io/library/nginx:1.27\n    networks: [h]\n{top}"
        );
        assert!(
            is_power(check_compose_files(
                &[file("compose.yaml", &text)],
                &roots()
            )),
            "{top}"
        );
    }
    let service = compose("    networks:\n      host: {}\n");
    assert!(is_power(check_compose_files(&[service], &roots())));
    let fine = "services:\n  web:\n    image: docker.io/library/nginx:1.27\n    networks: [front]\nnetworks:\n  front: {}\n";
    assert!(check_compose_files(&[file("compose.yaml", fine)], &roots()).is_ok());
}

// M7: roots.

#[test]
fn more_folders_are_never_roots() {
    for root in [
        "/var",
        "/opt",
        "/lib/modules",
        "/lib64",
        "/home/sam/.config",
        "/home/sam/.local/share",
        "/srv/systemd/x",
    ] {
        assert!(!bind_root_ok(root), "{root}");
    }
    for root in ["/srv/media", "/opt/media", "/var/media", "/home/sam/films"] {
        assert!(bind_root_ok(root), "{root}");
    }
}

// M8: one YAML document.

#[test]
fn compose_with_two_documents_is_refused() {
    let text = "services:\n  web:\n    image: docker.io/library/nginx:1.27\n---\nservices:\n  web:\n    privileged: true\n";
    assert!(check_compose_files(&[file("compose.yaml", text)], &roots()).is_err());
}

#[test]
fn tricks_stay_refused_with_powers() {
    let powers = Limits::new(&[ALLOW_STACK_POWERS.to_string()], &[]);
    let anchored = file(
        "compose.yaml",
        "x-base: &b\n  image: docker.io/library/nginx:1.27\nservices:\n  web: *b\n",
    );
    assert!(check_compose_files(&[anchored], &powers).is_err());
    let interpolated = compose("    privileged: ${PRIV}\n");
    assert!(check_compose_files(&[interpolated], &powers).is_err());
}

#[test]
fn bind_sources_lists_every_mounted_folder() {
    use crate::stacks::StackKind;
    let quadlet = [
        container(
            "Volume=/srv/media/a:/a\nVolume=data.volume:/d\nMount=type=bind,source=/srv/media/b,target=/b\n",
        ),
        file(
            "data.volume",
            "[Volume]\nDevice=/srv/media/c\nOptions=bind\n",
        ),
    ];
    assert_eq!(
        bind_sources(StackKind::Quadlet, &quadlet),
        vec!["/srv/media/a", "/srv/media/b", "/srv/media/c"]
    );
    let compose_files = [compose(
        "    volumes:\n      - ./data:/data\n      - cache:/cache\n      - type: bind\n        source: /srv/media/d\n        target: /d\n",
    )];
    assert_eq!(
        bind_sources(StackKind::Compose, &compose_files),
        vec!["./data", "/srv/media/d"]
    );
}

// Third review (2026-12-13): allow-lists without stack_powers.

#[test]
fn quadlet_keys_outside_the_allow_list_are_refused() {
    for line in [
        "MadeUpFutureKey=1\n",
        "SeccompProfile=/srv/media/profile.json\n",
        "Annotation=io.podman.annotations.privileged=true\n",
        "EnvironmentHost=true\n",
        "HealthLogDestination=/etc/cron.d\n",
        "UIDMap=0:0:1\n",
    ] {
        assert!(
            is_power(check_quadlet_files(&[container(line)], &roots())),
            "{line}"
        );
    }
    for text in [
        "[Image]\nImage=docker.io/library/nginx:1.27\nAuthFile=/root/auth.json\n",
        "[Image]\nImage=docker.io/library/nginx:1.27\nTLSVerify=false\n",
        "[Image]\nImage=docker.io/library/nginx:1.27\nCertDir=/etc/x\n",
        "[Network]\nInterfaceName=eth0\n",
        "[Network]\nDriver=made-up\n",
        "[Volume]\nDriver=made-up\n",
    ] {
        let name = if text.starts_with("[Image]") {
            "web.image"
        } else if text.starts_with("[Network]") {
            "web.network"
        } else {
            "web.volume"
        };
        assert!(
            is_power(check_quadlet_files(&[file(name, text)], &roots())),
            "{text}"
        );
    }
    // With stack_powers the allow-list is off.
    assert!(check_quadlet_files(&[container("SeccompProfile=/srv/x.json\n")], &powers()).is_ok());
}

#[test]
fn log_options_never_write_a_host_file() {
    for line in [
        "LogOpt=path=/etc/cron.d/job\n",
        "LogDriver=passthrough\n",
        "LogDriver=syslog\n",
    ] {
        assert!(
            is_power(check_quadlet_files(&[container(line)], &roots())),
            "{line}"
        );
    }
    for line in [
        "LogDriver=journald\n",
        "LogOpt=max-size=10m\n",
        "LogOpt=tag=web\n",
    ] {
        assert!(
            check_quadlet_files(&[container(line)], &roots()).is_ok(),
            "{line}"
        );
    }
    let kube = file("app.kube", "[Kube]\nYaml=app.yaml\nLogDriver=passthrough\n");
    let yaml = file("app.yaml", "kind: Pod\n");
    assert!(is_power(check_quadlet_files(&[kube, yaml], &roots())));
}

#[test]
fn systemd_specifiers_are_refused() {
    // Checked on Podman 5.4.2: host.container with Network=%p ran with
    // NetworkMode host.
    for (name, text) in [
        (
            "host.container",
            "[Container]\nImage=docker.io/library/busybox:1.37\nNetwork=%p\n",
        ),
        (
            "host.container",
            "[Container]\nImage=docker.io/library/busybox:1.37\nNetwork=%N\n",
        ),
        (
            "unconfined.container",
            "[Container]\nImage=docker.io/library/busybox:1.37\nUserNS=%p\n",
        ),
        (
            "web.container",
            "[Unit]\nDescription=%n\n[Container]\nImage=docker.io/library/busybox:1.37\n",
        ),
        (
            "web.container",
            "[Container]\nImage=docker.io/library/busybox:1.37\nVolume=%t/x:/x\n",
        ),
    ] {
        assert!(
            is_power(check_quadlet_files(&[file(name, text)], &roots())),
            "{text}"
        );
    }
    for line in [
        "Environment=HOME_HERE=%h/notes\n",
        "Environment=RATE=50%%\n",
        "HealthCmd=date +%%s\n",
    ] {
        assert!(
            check_quadlet_files(&[container(line)], &roots()).is_ok(),
            "{line}"
        );
    }
}

#[test]
fn kube_keys_are_read_without_case() {
    // Checked on Podman 5.4.2: HostNetwork with a capital H gave the pod
    // the host's network.
    for yaml in [
        "spec:\n  HostNetwork: true\n",
        "spec:\n  HOSTPID: true\n",
        "spec:\n  volumes:\n    - name: r\n      HostPath:\n        Path: /\n",
        "spec:\n  containers:\n    - name: a\n      SecurityContext:\n        Privileged: true\n",
        "spec:\n  containers:\n    - name: a\n      securityContext:\n        Capabilities:\n          Add: [SYS_ADMIN]\n",
        "spec:\n  securityContext:\n    seccompProfile:\n      type: Localhost\n      localhostProfile: x.json\n",
        "spec:\n  hostUsers: true\n",
        "spec:\n  securityContext:\n    sysctls:\n      - name: kernel.core_pattern\n        value: x\n",
        "metadata:\n  annotations:\n    IO.Podman.Annotations.Privileged/a: \"true\"\n",
    ] {
        assert!(kube_power(yaml, &roots()).is_some(), "{yaml}");
    }
}

#[test]
fn values_of_allowed_keys_are_checked() {
    for line in [
        "Sysctl=kernel.core_pattern=|/tmp/x\n",
        "Sysctl=net.ipv4.ping_group_range=0 1 vm.overcommit_memory=1\n",
        "GroupAdd=keep-groups\n",
        "UserNS=ns:/proc/1/ns/user\n",
    ] {
        assert!(
            is_power(check_quadlet_files(&[container(line)], &roots())),
            "{line}"
        );
    }
    for line in [
        "Sysctl=net.ipv4.ping_group_range=0 2000000\n",
        "GroupAdd=video\n",
        "UserNS=keep-id\n",
    ] {
        assert!(
            check_quadlet_files(&[container(line)], &roots()).is_ok(),
            "{line}"
        );
    }
}

#[test]
fn compose_keys_outside_the_allow_list_are_refused() {
    for service in [
        "    post_start:\n      - command: chmod 777 /host\n        privileged: true\n        user: root\n",
        "    pre_stop:\n      - command: x\n",
        "    gpus: all\n",
        "    deploy:\n      resources:\n        reservations:\n          devices:\n            - capabilities: [gpu]\n",
        "    logging:\n      driver: syslog\n",
        "    logging:\n      options:\n        path: /etc/x\n",
        "    sysctls:\n      kernel.core_pattern: x\n",
        "    sysctls: [\"vm.swappiness=0\"]\n",
        "    volumes:\n      - type: bind\n        source: /srv/media/a\n        target: /a\n        bind:\n          propagation: rshared\n",
        "    network_mode: \"ns:/proc/1/ns/net\"\n",
        "    made_up_future_key: 1\n",
        "    group_add: [keep-groups]\n",
        "    userns_mode: \"ns:/proc/1/ns/user\"\n",
        "    ipc: \"container:other\"\n",
        "    pid: \"service:db\"\n",
    ] {
        assert!(
            is_power(check_compose_files(&[compose(service)], &roots())),
            "{service}"
        );
    }
    let fine = compose(
        "    deploy:\n      resources:\n        limits:\n          cpus: \"1.5\"\n          memory: 512M\n    logging:\n      driver: json-file\n      options:\n        max-size: 10m\n    sysctls:\n      net.ipv4.ip_unprivileged_port_start: 0\n    x-note: free text\n    group_add: [video]\n    userns_mode: keep-id\n    ipc: private\n",
    );
    assert!(check_compose_files(&[fine], &roots()).is_ok());
    let top = file(
        "compose.yaml",
        "services:\n  web:\n    image: docker.io/library/nginx:1.27\nvolumes:\n  data:\n    driver_opts:\n      type: none\n      o: bind\n      device: /srv/media/a\n      made-up: 1\n",
    );
    assert!(is_power(check_compose_files(&[top], &roots())));
}

#[test]
fn a_source_with_dot_dot_is_refused_not_cleaned() {
    for line in [
        "Volume=/srv/media/../media/films:/films\n",
        "EnvironmentFile=conf/../web.env\n",
    ] {
        assert!(
            is_power(check_quadlet_files(&[container(line)], &roots())),
            "{line}"
        );
    }
    let text = "    volumes:\n      - ./data/../data:/data\n";
    assert!(is_power(check_compose_files(&[compose(text)], &roots())));
}

#[test]
fn a_mount_inside_a_writable_mount_is_refused() {
    let nested = compose("    volumes:\n      - ./data:/data\n      - ./data/sub:/sub\n");
    assert!(is_power(check_compose_files(&[nested], &roots())));
    let read_only = compose("    volumes:\n      - ./data:/data:ro\n      - ./data/sub:/sub\n");
    assert!(check_compose_files(&[read_only], &roots()).is_ok());
    let side_by_side = compose("    volumes:\n      - ./data:/data\n      - ./data2:/data2\n");
    assert!(check_compose_files(&[side_by_side], &roots()).is_ok());
    let quadlets = [
        container("Volume=/srv/media:/media\n"),
        file(
            "other.container",
            "[Container]\nImage=docker.io/library/nginx:1.27\nVolume=/srv/media/films:/films:ro\n",
        ),
    ];
    assert!(is_power(check_quadlet_files(&quadlets, &roots())));
    let shared_same = [
        container("Volume=/srv/media/downloads:/downloads\n"),
        file(
            "other.container",
            "[Container]\nImage=docker.io/library/nginx:1.27\nVolume=/srv/media/downloads:/downloads\n",
        ),
    ];
    assert!(check_quadlet_files(&shared_same, &roots()).is_ok());
}

// Final check (2026-12-13): values get allow-lists too.

#[test]
fn kube_files_need_stack_powers() {
    let kube = file("app.kube", "[Kube]\nYaml=app.yaml\n");
    let yaml = file("app.yaml", "kind: Pod\nspec:\n  containers: []\n");
    assert!(is_power(check_quadlet_files(
        &[kube.clone(), yaml.clone()],
        &roots()
    )));
    assert!(check_quadlet_files(&[kube, yaml], &powers()).is_ok());
}

#[test]
fn network_values_are_a_short_list() {
    for line in [
        "Network=pasta:--map-gw\n",
        "Network=slirp4netns:allow_host_loopback=true\n",
        "Network=bridge:ip=10.88.0.5,parent=eth0\n",
        "Network=container:other\n",
        "Network=ns:/proc/1/ns/net\n",
        "Network=private:ip=10.0.0.2\n",
        "Network=bad name\n",
    ] {
        assert!(
            is_power(check_quadlet_files(&[container(line)], &roots())),
            "{line}"
        );
    }
    for line in [
        "Network=none\n",
        "Network=bridge:ip=10.88.0.5,alias=web\n",
        "Network=media-net\n",
    ] {
        assert!(
            check_quadlet_files(&[container(line)], &roots()).is_ok(),
            "{line}"
        );
    }
    // A .network named must be one of this stack's files.
    assert!(is_power(check_quadlet_files(
        &[container("Network=other.network\n")],
        &roots()
    )));
    let own = file("web.network", "[Network]\nSubnet=10.89.0.0/24\n");
    assert!(check_quadlet_files(&[container("Network=web.network\n"), own], &roots()).is_ok());
}

#[test]
fn root_and_empty_users_are_refused() {
    for line in [
        "User=00\n",
        "User=000:0\n",
        "User=1000:0\n",
        "User=\n",
        "Group=root\n",
        "User=root\n",
    ] {
        assert!(
            is_power(check_quadlet_files(&[container(line)], &roots())),
            "{line}"
        );
    }
    assert!(check_quadlet_files(&[container("User=1000:1000\n")], &roots()).is_ok());
    for user in ["\"00\"", "\"0:0\"", "0"] {
        let text = format!("    user: {user}\n");
        assert!(
            is_power(check_compose_files(&[compose(&text)], &roots())),
            "{user}"
        );
    }
}

#[test]
fn userns_timezone_and_image_values() {
    for line in [
        "UserNS=auto\n",
        "UserNS=keep-id:uid=1000,mapping=x\n",
        "UserNS=host\n",
        "Timezone=../../etc/x\n",
        "Image=oci-archive:/srv/media/x.tar\n",
        "Image=containers-storage:nginx\n",
        "Image=docker-daemon:nginx:1.27\n",
        "Image=dir:/tmp/x\n",
    ] {
        let text = if line.starts_with("Image") {
            format!("[Container]\n{line}")
        } else {
            format!("[Container]\nImage=docker.io/library/nginx:1.27\n{line}")
        };
        assert!(
            is_power(check_quadlet_files(
                &[file("web.container", &text)],
                &roots()
            )),
            "{line}"
        );
    }
    for line in [
        "UserNS=auto:size=65536\n",
        "UserNS=keep-id:uid=1000,gid=1000\n",
        "Timezone=Europe/Berlin\n",
        "Timezone=local\n",
    ] {
        assert!(
            check_quadlet_files(&[container(line)], &roots()).is_ok(),
            "{line}"
        );
    }
    assert!(
        check_quadlet_files(
            &[file(
                "web.container",
                "[Container]\nImage=docker://ghcr.io/example/web:1\n"
            )],
            &roots()
        )
        .is_ok()
    );
    let text = "    userns_mode: auto\n";
    assert!(is_power(check_compose_files(&[compose(text)], &roots())));
}

#[test]
fn network_drivers_and_options_stay_on_the_machine() {
    for text in [
        "[Network]\nDriver=macvlan\n",
        "[Network]\nDriver=ipvlan\n",
        "[Network]\nOptions=parent=eth0\n",
        "[Network]\nIPAMDriver=dhcp\n",
    ] {
        assert!(
            is_power(check_quadlet_files(&[file("lan.network", text)], &roots())),
            "{text}"
        );
    }
    assert!(
        check_quadlet_files(
            &[file(
                "lan.network",
                "[Network]\nOptions=mtu=1400,isolate=true\n"
            )],
            &roots()
        )
        .is_ok()
    );
    let top = |network: &str| {
        file(
            "compose.yaml",
            &format!(
                "services:\n  web:\n    image: docker.io/library/nginx:1.27\nnetworks:\n  lan:\n{network}"
            ),
        )
    };
    for network in [
        "    driver: macvlan\n",
        "    driver_opts:\n      parent: eth0\n",
        "    ipam:\n      driver: dhcp\n",
    ] {
        assert!(
            is_power(check_compose_files(&[top(network)], &roots())),
            "{network}"
        );
    }
    assert!(
        check_compose_files(
            &[top(
                "    driver_opts:\n      com.docker.network.driver.mtu: \"1400\"\n"
            )],
            &roots()
        )
        .is_ok()
    );
}

#[test]
fn a_stack_without_powers_never_reaches_a_protected_containers_volume() {
    // Pinned (2026-12-24): today stacks are written only with stack_powers.
    // Should writing ever be allowed without it, no spelling may name the
    // volume of Caddy, Bottleship or Ghostship.
    let books = roots().for_stack("books");
    for name in ["caddy_data", "bottleship-data", "ghostship-data"] {
        assert!(
            is_power(check_quadlet_files(
                &[container(&format!("Volume={name}:/data\n"))],
                &books
            )),
            "{name}"
        );
        let volume = file("db.volume", &format!("[Volume]\nVolumeName={name}\n"));
        assert!(
            is_power(check_quadlet_files(
                &[container("Volume=db.volume:/data\n"), volume],
                &books
            )),
            "{name}"
        );
        for definition in [
            format!("    external: true\n    name: {name}\n"),
            format!("    external:\n      name: {name}\n"),
            format!("    name: {name}\n"),
        ] {
            let text = format!(
                "services:\n  web:\n    image: docker.io/library/nginx:1.27\n    volumes:\n      - db:/data\nvolumes:\n  db:\n{definition}"
            );
            assert!(
                is_power(check_compose_files(&[file("compose.yaml", &text)], &books)),
                "{definition}"
            );
        }
        // (A name with no definition of its own passes: the engine makes
        // it this stack's, `books_<name>`, or refuses the file. See
        // `writes_stacks` for what running without powers would need.)
    }
}

#[test]
fn named_volumes_are_the_stacks_own() {
    let books = roots().for_stack("books");
    // Another stack's volume, or one with no stack name known.
    assert!(is_power(check_quadlet_files(
        &[container("Volume=media-db:/db\n")],
        &books
    )));
    assert!(is_power(check_quadlet_files(
        &[container("Volume=books-db:/db\n")],
        &roots()
    )));
    // Even this stack's own name: only through its own .volume files.
    assert!(is_power(check_quadlet_files(
        &[container("Volume=books-db:/db\n")],
        &books
    )));
    assert!(is_power(check_quadlet_files(
        &[container("Volume=books_db:/db\n")],
        &books
    )));
    // A path in the container only: an anonymous volume.
    assert!(check_quadlet_files(&[container("Volume=/db\n")], &books).is_ok());
    assert!(is_power(check_quadlet_files(
        &[container("Volume=booksdb:/db\n")],
        &books
    )));
    // A .volume file: this stack's, with this stack's name.
    assert!(is_power(check_quadlet_files(
        &[container("Volume=db.volume:/db\n")],
        &books
    )));
    let volume = |name: &str| file("db.volume", &format!("[Volume]\nVolumeName={name}\n"));
    assert!(
        check_quadlet_files(
            &[container("Volume=db.volume:/db\n"), volume("books_db")],
            &books
        )
        .is_ok()
    );
    assert!(is_power(check_quadlet_files(
        &[container("Volume=db.volume:/db\n"), volume("media_db")],
        &books
    )));
    // Secrets are the machine's too.
    assert!(is_power(check_quadlet_files(
        &[container("Secret=db-password\n")],
        &books
    )));
    // Compose: never external, never renamed.
    for definition in [
        "    external: true\n",
        "    external: false\n",
        "    external:\n      name: media_db\n",
        "    name: media_db\n",
        "    name: db\n",
    ] {
        let text = format!(
            "services:\n  web:\n    image: docker.io/library/nginx:1.27\n    volumes:\n      - db:/db\nvolumes:\n  db:\n{definition}"
        );
        assert!(
            is_power(check_compose_files(&[file("compose.yaml", &text)], &books)),
            "{definition}"
        );
    }
}

#[test]
fn env_files_never_sit_in_a_mounted_folder() {
    let text = "    env_file: data/app.env\n    volumes:\n      - ./data:/data\n";
    assert!(is_power(check_compose_files(&[compose(text)], &roots())));
    let apart = "    env_file: app.env\n    volumes:\n      - ./data:/data\n";
    assert!(check_compose_files(&[compose(apart)], &roots()).is_ok());
    // group_add is a deciding key: no ${...} in it.
    let text = "    group_add: [\"${GROUP}\"]\n";
    assert!(is_power(check_compose_files(&[compose(text)], &roots())));
}

#[test]
fn mounts_of_volumes_and_images_are_the_stacks_own() {
    let books = roots().for_stack("books");
    let volume = file("db.volume", "[Volume]\nVolumeName=books_db\n");
    for line in [
        "Mount=type=volume,source=media_db,destination=/db\n",
        "Mount=type=volume,src=books_db,dst=/db\n",
        "Mount=type=volume,source=other.volume,destination=/db\n",
        "Mount=type=image,source=other.image,destination=/img\n",
        "Mount=type=image,source=oci-archive:/tmp/x,destination=/img\n",
        "Mount=type=image,destination=/img\n",
        "Image=other.image\n",
        "Image=other.build\n",
    ] {
        let text = if line.starts_with("Image=") {
            format!("[Container]\n{line}")
        } else {
            format!("[Container]\nImage=docker.io/library/nginx:1.27\n{line}")
        };
        assert!(
            is_power(check_quadlet_files(
                &[file("web.container", &text), volume.clone()],
                &books
            )),
            "{line}"
        );
    }
    for line in [
        "Mount=type=volume,source=db.volume,destination=/db\n",
        "Mount=type=volume,destination=/scratch\n",
        "Mount=type=image,source=docker.io/library/busybox:1.37,destination=/img\n",
        "Mount=type=tmpfs,destination=/tmp\n",
    ] {
        assert!(
            check_quadlet_files(&[container(line), volume.clone()], &books).is_ok(),
            "{line}"
        );
    }
}

#[test]
fn volume_options_are_on_the_list() {
    let books = roots().for_stack("books");
    let volume = file("db.volume", "[Volume]\nVolumeName=books_db\n");
    for line in [
        "Volume=db.volume:/db:O,upperdir=/etc/cron.d,workdir=/etc/x\n",
        "Volume=db.volume:/db:O\n",
        "Volume=db.volume:/db:ro:z\n",
        "Volume=db.volume:/db:idmap=uids=0-1-1\n",
        "Volume=db.volume:/db:rbind\n",
    ] {
        assert!(
            is_power(check_quadlet_files(
                &[container(line), volume.clone()],
                &books
            )),
            "{line}"
        );
    }
    for line in [
        "Volume=db.volume:/db:ro,Z\n",
        "Volume=db.volume:/db:U,nocopy,nosuid,nodev,noexec\n",
        "Volume=db.volume:/db\n",
    ] {
        assert!(
            check_quadlet_files(&[container(line), volume.clone()], &books).is_ok(),
            "{line}"
        );
    }
}

#[test]
fn podman_args_words_are_only_values_of_safe_options() {
    for args in [
        "--memory 1g docker.io/evil/image",
        "--init sh",
        "/bin/sh",
        "--memory=1g extra",
    ] {
        assert!(
            is_power(check_quadlet_files(
                &[container(&format!("PodmanArgs={args}\n"))],
                &roots()
            )),
            "{args}"
        );
    }
    for args in [
        "--memory 1g",
        "--memory 1g --cpus 2 --init",
        "--cpus=2 --pids-limit 100",
    ] {
        assert!(
            check_quadlet_files(&[container(&format!("PodmanArgs={args}\n"))], &roots()).is_ok(),
            "{args}"
        );
    }
}

#[test]
fn units_depend_only_on_the_stacks_own() {
    let web = |unit: &str| {
        file(
            "web.container",
            &format!("[Unit]\n{unit}\n[Container]\nImage=docker.io/library/nginx:1.27\n"),
        )
    };
    let db = file(
        "db.container",
        "[Container]\nImage=docker.io/library/redis:7\n",
    );
    for unit in [
        "Requires=sshd.service",
        "Wants=caddy.service",
        "After=other-stack.service",
        "BindsTo=ghostship.service",
        "PartOf=bottleship.service",
        "Before=shutdown.target",
    ] {
        assert!(
            is_power(check_quadlet_files(&[web(unit), db.clone()], &roots())),
            "{unit}"
        );
    }
    for unit in [
        "Requires=db.service",
        "After=db.service network-online.target",
        "Wants=network-online.target",
        "Before=multi-user.target",
    ] {
        assert!(
            check_quadlet_files(&[web(unit), db.clone()], &roots()).is_ok(),
            "{unit}"
        );
    }
}
