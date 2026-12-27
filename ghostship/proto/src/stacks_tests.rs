#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;

fn place() -> StackPlace {
    StackPlace {
        kind: StackKind::Quadlet,
        role: FolderRole::Stacks,
        folder: 0,
        name: "media".into(),
    }
}

fn same_after_json<T>(value: &T)
where
    T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
{
    let text = serde_json::to_string(value).unwrap();
    let back: T = serde_json::from_str(&text).unwrap();
    assert_eq!(&back, value, "{text}");
}

#[test]
fn every_stack_message_round_trips() {
    let file = StackFile {
        name: "web.container".into(),
        text: "[Container]\nImage=example.com/web:1\n".into(),
    };
    let summary = StackSummary {
        place: place(),
        writable: true,
        protected: false,
        previous: true,
        files: vec![StackFileInfo {
            name: "web.container".into(),
            kind: "container".into(),
            hmac: "ab12".into(),
            bytes: 40,
        }],
        units: vec![StackUnit {
            name: "web.service".into(),
            file: "web.container".into(),
            active: "active".into(),
            sub: "running".into(),
        }],
        containers: vec!["systemd-web".into()],
        warnings: vec![StackWarning {
            kind: WarningKind::SelinuxNoLabel,
            file: "web.container".into(),
            detail: "/srv/media".into(),
        }],
    };
    same_after_json(&StacksAsk { id: 1, at: 2 });
    same_after_json(&StacksPage {
        id: 1,
        at: 2,
        page: 0,
        pages: 1,
        truncated: false,
        engine: Engine::Podman,
        selinux: Some(true),
        stacks: vec![summary.clone()],
        bind_roots: vec!["/srv/media".into()],
    });
    same_after_json(&StackReadRequest {
        id: 3,
        at: 4,
        place: place(),
    });
    same_after_json(&StackFilesPage {
        id: 3,
        page: 0,
        pages: 1,
        files: vec![file.clone()],
    });
    same_after_json(&StackWriteRequest {
        id: 5,
        at: 6,
        place: place(),
        files: vec![file],
        remove: vec!["old.container".into()],
        expect: vec![StackFileMark {
            name: "web.container".into(),
            hmac: "ab12".into(),
        }],
        deploy: true,
        put_back_on_failure: true,
    });
    for action in [
        StackAction::Deploy,
        StackAction::Start,
        StackAction::Stop,
        StackAction::Restart,
        StackAction::Undo,
        StackAction::Remove,
    ] {
        same_after_json(&StackActRequest {
            id: 7,
            at: 8,
            place: place(),
            action,
            expect: Vec::new(),
        });
    }
    same_after_json(&StackDone {
        id: 7,
        ok: true,
        message: "Deployed.".into(),
        watched: Vec::new(),
        summary: Some(summary),
        output: vec!["Started web.service".into()],
    });
    same_after_json(&Seat {
        host: "0123456789abcdef".into(),
        account: "robot".into(),
        rootless: true,
    });
}

#[test]
fn requests_refuse_unknown_fields() {
    let text = r#"{"id":1,"at":2,"place":{"kind":"quadlet","role":"stacks","folder":0,"name":"x"},"action":"stop","force":true}"#;
    assert!(serde_json::from_str::<StackActRequest>(text).is_err());
}

#[test]
fn only_ghostships_own_folders_are_written() {
    assert!(FolderRole::Stacks.writable());
    assert!(FolderRole::ComposeStacks.writable());
    assert!(!FolderRole::Quadlets.writable());
    assert!(!FolderRole::Compose.writable());
}

#[test]
fn stack_requests_answer_their_id() {
    let write = crate::ToGhostship::StackWrite(StackWriteRequest {
        id: 7,
        at: 9,
        place: place(),
        files: Vec::new(),
        remove: Vec::new(),
        expect: Vec::new(),
        deploy: false,
        put_back_on_failure: false,
    });
    assert_eq!(write.id(), Some(7));
    assert_eq!(write.at(), 9);
    let ask = crate::ToGhostship::StacksAsk(StacksAsk { id: 3, at: 4 });
    assert_eq!((ask.id(), ask.at()), (Some(3), 4));
}

#[test]
fn stack_words_are_known_and_host_only() {
    for word in ["stack_read", "stack_write", "stack_powers"] {
        assert!(crate::ALLOW_WORDS.contains(&word));
        assert!(crate::HOST_ONLY_WORDS.contains(&word));
    }
    // Every host-only word is a known word.
    assert!(
        crate::HOST_ONLY_WORDS
            .iter()
            .all(|word| crate::ALLOW_WORDS.contains(word))
    );
    // So is every word the host's code turns on, and none is both.
    assert!(crate::CODE_ONLY_WORDS.iter().all(
        |word| crate::ALLOW_WORDS.contains(word) && !crate::HOST_ONLY_WORDS.contains(word)
    ));
    // A bit each in Bottleship's reach.
    assert!(crate::ALLOW_WORDS.len() <= 64);
}

#[test]
fn a_hello_without_seat_still_reads() {
    let text = r#"{"kind":"hello","version":"1","hostname":"h","os":"Linux","arch":"x86_64","allowed":[],"features":[]}"#;
    let hello: crate::FromGhostship = serde_json::from_str(text).unwrap();
    assert!(matches!(
        hello,
        crate::FromGhostship::Hello { seat: None, .. }
    ));
}

#[test]
fn an_old_hello_reader_ignores_seat() {
    #[derive(Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    #[allow(dead_code)]
    enum OldFrom {
        Hello {
            version: String,
            hostname: String,
            os: String,
            arch: String,
            allowed: Vec<String>,
            #[serde(default)]
            features: Vec<String>,
        },
    }
    let hello = crate::FromGhostship::Hello {
        version: "1".into(),
        hostname: "h".into(),
        os: "Linux".into(),
        arch: "x86_64".into(),
        allowed: Vec::new(),
        features: Vec::new(),
        seat: Some(Seat {
            host: "0123456789abcdef".into(),
            account: "robot".into(),
            rootless: true,
        }),
        details: None,
    };
    let text = serde_json::to_string(&hello).unwrap();
    assert!(serde_json::from_str::<OldFrom>(&text).is_ok(), "{text}");
}

#[test]
fn unit_names_follow_quadlet() {
    use files::unit_names;
    assert_eq!(unit_names("container", "web", ""), ["web.service"]);
    assert_eq!(
        unit_names(
            "container",
            "web",
            "[Container]\nImage=x\nServiceName=webapp\n"
        ),
        ["webapp.service"]
    );
    assert_eq!(unit_names("pod", "media", ""), ["media-pod.service"]);
    assert_eq!(unit_names("network", "net", ""), ["net-network.service"]);
    assert_eq!(unit_names("volume", "data", ""), ["data-volume.service"]);
    assert_eq!(unit_names("kube", "app", ""), ["app.service"]);
    assert_eq!(unit_names("image", "base", ""), ["base-image.service"]);
    assert!(unit_names("env", "web", "").is_empty());
}

#[test]
fn file_kinds_by_name() {
    use files::file_kind;
    assert_eq!(file_kind("web.container"), Some("container"));
    assert_eq!(file_kind("compose.yaml"), Some("compose"));
    assert_eq!(file_kind("docker-compose.yml"), Some("compose"));
    assert_eq!(file_kind("web.env"), Some("env"));
    assert_eq!(file_kind("app.yaml"), Some("yaml"));
    assert_eq!(file_kind("x.build"), Some("build"));
    assert_eq!(file_kind(".container"), None);
    assert_eq!(file_kind("notes.txt"), None);
}

fn kinds(warnings: &[StackWarning]) -> Vec<WarningKind> {
    warnings.iter().map(|warning| warning.kind).collect()
}

#[test]
fn selinux_bind_without_label_warns() {
    use files::selinux_warnings;
    let quadlet = |volume: &str| format!("[Container]\nImage=example.com/web:1\nVolume={volume}\n");
    let file = "web.container";
    assert_eq!(
        kinds(&selinux_warnings(
            file,
            StackKind::Quadlet,
            &quadlet("/srv/media:/media:ro")
        )),
        [WarningKind::SelinuxNoLabel]
    );
    assert!(
        selinux_warnings(file, StackKind::Quadlet, &quadlet("/srv/media:/media:ro,Z")).is_empty()
    );
    assert!(selinux_warnings(file, StackKind::Quadlet, &quadlet("media.volume:/media")).is_empty());
    assert_eq!(
        kinds(&selinux_warnings(
            file,
            StackKind::Quadlet,
            &quadlet("/home:/h:Z")
        )),
        [WarningKind::SelinuxSystemFolder]
    );
    let mount = "[Container]\nMount=type=bind,source=/srv/x,destination=/x\n";
    assert_eq!(
        kinds(&selinux_warnings(file, StackKind::Quadlet, mount)),
        [WarningKind::SelinuxNoLabel]
    );
    let short =
        "services:\n  web:\n    image: example.com/web:1\n    volumes:\n      - ./data:/data\n";
    let warned = selinux_warnings("compose.yaml", StackKind::Compose, short);
    assert_eq!(kinds(&warned), [WarningKind::SelinuxNoLabel]);
    assert_eq!(warned[0].detail, "./data");
    let long = "services:\n  web:\n    image: example.com/web:1\n    volumes:\n      - type: bind\n        source: ./data\n        target: /data\n        bind:\n          selinux: z\n";
    assert!(selinux_warnings("compose.yaml", StackKind::Compose, long).is_empty());
}

#[test]
fn system_folders_are_exact() {
    use files::is_system_folder;
    for path in [
        "/",
        "/etc",
        "/etc/",
        "/home",
        "/home/robot",
        "/var/lib",
        "/srv",
    ] {
        assert!(is_system_folder(path), "{path}");
    }
    for path in [
        "/srv/media",
        "/home/robot/media",
        "/var/lib/app",
        "/etcetera",
    ] {
        assert!(!is_system_folder(path), "{path}");
    }
}

#[test]
fn the_names_a_stack_file_can_run_are_all_found() {
    use files::held_image_names as names;
    assert_eq!(
        names("container", "[Container]\nImage=example.com/web:1\n"),
        ["example.com/web:1"]
    );
    // A name that is another quadlet file, or holds a variable, is no
    // image's name.
    assert!(names("container", "[Container]\nImage=web.image\n").is_empty());
    assert!(names("container", "[Container]\nImage=web.build\n").is_empty());
    assert!(names("container", "[Container]\nImage=example.com/web:%i\n").is_empty());
    assert_eq!(
        names("image", "[Image]\nImage=example.com/web:1\n"),
        ["example.com/web:1"]
    );
    assert_eq!(
        names("build", "[Build]\nImageTag=localhost/web:latest\n"),
        ["localhost/web:latest"]
    );
    let compose = "services:\n  web:\n    image: example.com/web:1\n  db:\n    image: db:${TAG}\n  again:\n    image: example.com/web:1\n";
    assert_eq!(names("compose", compose), ["example.com/web:1"]);
    // A pod's YAML: every container, the ones that run first too, in each
    // document.
    let pod = "kind: Pod\nspec:\n  initContainers:\n    - name: first\n      image: example.com/first:1\n  containers:\n    - name: web\n      image: example.com/web:1\n---\nkind: Deployment\nspec:\n  template:\n    spec:\n      containers:\n        - image: example.com/deep:2\n";
    assert_eq!(
        names("yaml", pod),
        [
            "example.com/deep:2",
            "example.com/first:1",
            "example.com/web:1"
        ]
    );
    assert!(names("env", "IMAGE=example.com/web:1\n").is_empty());
    assert!(names("yaml", ": not yaml : [").is_empty());
}

#[test]
fn protection_marks_and_pods_are_read() {
    use files::{images, marked_protected, pod_of};
    let text =
        "[Container]\nImage=example.com/web:1\nPod=media.pod\nLabel=ghostship.protected=true\n";
    assert!(marked_protected("container", text));
    assert_eq!(pod_of(text).as_deref(), Some("media"));
    assert_eq!(images("container", text), ["example.com/web:1"]);
    assert!(!marked_protected(
        "container",
        "[Container]\nLabel=app=web\n"
    ));
    let compose = "services:\n  web:\n    image: example.com/web:1\n    labels:\n      ghostship.protected: \"true\"\n";
    assert!(marked_protected("compose", compose));
    assert_eq!(images("compose", compose), ["example.com/web:1"]);
    // Continued lines and comments.
    let continued = "[Container]\n# Image=example.com/not:1\nImage=example.com/\\\n";
    assert_eq!(images("container", continued).len(), 1);
}

fn summary(name: &str, padding: usize) -> StackSummary {
    StackSummary {
        place: StackPlace {
            name: name.into(),
            ..place()
        },
        writable: false,
        protected: false,
        previous: false,
        files: Vec::new(),
        units: Vec::new(),
        containers: vec!["x".repeat(padding)],
        warnings: Vec::new(),
    }
}

#[test]
fn stack_pages_fit_and_are_numbered() {
    let empty = stacks_pages(1, 2, Engine::Podman, None, Vec::new(), false);
    assert_eq!(empty.len(), 1);
    assert!(empty[0].stacks.is_empty());
    let big: Vec<StackSummary> = (0..40).map(|n| summary(&format!("s{n}"), 4000)).collect();
    let pages = stacks_pages(1, 2, Engine::Podman, Some(true), big, false);
    assert!(pages.len() > 1);
    let total: usize = pages.iter().map(|page| page.stacks.len()).sum();
    assert_eq!(total, 40);
    for (index, page) in pages.iter().enumerate() {
        assert_eq!(page.page as usize, index);
        assert_eq!(page.pages as usize, pages.len());
        assert!(!page.truncated);
        assert!(serde_json::to_vec(page).unwrap().len() <= crate::inventory::PAGE_BUDGET);
    }
    // One stack too big alone is left out, and said.
    let pages = stacks_pages(
        1,
        2,
        Engine::Podman,
        None,
        vec![summary("huge", 60_000)],
        false,
    );
    assert!(pages[0].truncated && pages[0].stacks.is_empty());
}

#[test]
fn file_pages_keep_every_file() {
    let files: Vec<StackFile> = (0..6)
        .map(|n| StackFile {
            name: format!("f{n}.container"),
            text: "x".repeat(20_000),
        })
        .collect();
    let pages = files_pages(4, files);
    let total: usize = pages.iter().map(|page| page.files.len()).sum();
    assert_eq!(total, 6);
    assert!(pages.iter().all(|page| page.pages as usize == pages.len()));
}

#[test]
fn a_deploy_fetches_first_only_what_a_unit_would() {
    let file = |name: &str, text: &str| StackFile {
        name: name.to_string(),
        text: text.to_string(),
    };
    let files = [
        file("web.container", "[Container]\nImage=ghcr.io/x/web\n"),
        file(
            "db.container",
            "[Container]\nImage=docker://docker.io/library/postgres:16\nPull=missing\n",
        ),
        file("lan.container", "[Container]\nImage=192.0.2.2:5000/app:1\n"),
        // Left to Podman: it pulls, or must not, or the name isn't settled.
        file(
            "new.container",
            "[Container]\nImage=ghcr.io/x/new\nPull=newer\n",
        ),
        file(
            "args.container",
            "[Container]\nImage=ghcr.io/x/args\nPodmanArgs=--pull=never\n",
        ),
        file("unit.container", "[Container]\nImage=app.image\n"),
        file("short.container", "[Container]\nImage=nginx:latest\n"),
        file("own.container", "[Container]\nImage=localhost/mine:1\n"),
        file("var.container", "[Container]\nImage=ghcr.io/x/web:${TAG}\n"),
        file("data.volume", "[Volume]\nImage=ghcr.io/x/vol\n"),
        file("dir.container", "[Container]\nImage=dir:./x/y\n"),
        file(
            "daemon.container",
            "[Container]\nImage=docker-daemon:host.example/x:1\n",
        ),
        file(
            "arch.container",
            "[Container]\nImage=ghcr.io/x/arch\nPodmanArgs=--platform linux/arm64\n",
        ),
        file(
            "if.container",
            "[Unit]\nConditionPathExists=/x\n\n[Container]\nImage=ghcr.io/x/if\n",
        ),
    ];
    assert_eq!(
        files::fetched_at_start(&files),
        [
            "192.0.2.2:5000/app:1",
            "docker.io/library/postgres:16",
            "ghcr.io/x/web:latest",
        ]
    );
}

#[test]
fn what_may_download_first_is_given_the_time() {
    assert!(StackAction::Deploy.may_download());
    assert!(StackAction::Undo.may_download());
    for quick in [
        StackAction::Start,
        StackAction::Stop,
        StackAction::Restart,
        StackAction::Remove,
    ] {
        assert!(!quick.may_download());
    }
}

fn quadlet(name: &str, text: &str) -> StackFile {
    StackFile {
        name: name.to_string(),
        text: text.to_string(),
    }
}

fn asked(files: &[StackFile]) -> Vec<(String, bool, String)> {
    files::named(files)
        .into_iter()
        .map(|named| (named.unit, named.pod, named.name))
        .collect()
}

#[test]
fn a_quadlet_file_asks_for_the_name_podman_would_be_given() {
    let one = |name: &str, text: &str| asked(&[quadlet(name, text)]);
    let container = |unit: &str, name: &str| vec![(unit.to_string(), false, name.to_string())];
    let pod = |unit: &str, name: &str| vec![(unit.to_string(), true, name.to_string())];
    assert_eq!(
        one("web.container", "[Container]\nImage=x\n"),
        container("web.service", "systemd-web")
    );
    // Without ContainerName= it is the unit's name, so ServiceName= counts.
    assert_eq!(
        one("web.container", "[Container]\nImage=x\nServiceName=site\n"),
        container("site.service", "systemd-site")
    );
    assert_eq!(
        one(
            "web.container",
            "[Container]\nContainerName=a\nContainerName=%N-app\n"
        ),
        container("web.service", "web-app")
    );
    assert_eq!(
        one(
            "web.container",
            "[Container]\nContainerName=a\nContainerName=\n"
        ),
        container("web.service", "systemd-web")
    );
    for args in ["--name other", "--memory 1g --name=other"] {
        let text = format!("[Container]\nContainerName=a\nPodmanArgs={args}\n");
        assert_eq!(
            one("web.container", &text),
            container("web.service", "other"),
            "{args}"
        );
    }
    // A pod's name may be given as `-n`, and the last one wins.
    for args in ["-n web", "--name a -n=web", "-nweb"] {
        let text = format!("[Pod]\nPodName=media\nPodmanArgs={args}\n");
        assert_eq!(
            one("media.pod", &text),
            pod("media-pod.service", "web"),
            "{args}"
        );
    }
    // An option written with escapes: which name it gives isn't known.
    assert_eq!(
        one(
            "web.container",
            "[Container]\nPodmanArgs=--na\\x6de=other\n"
        ),
        container("web.service", "--na\\x6de")
    );
    // A pod without PodName= is named for its file, not its unit.
    assert_eq!(
        one("media.pod", "[Pod]\nServiceName=m\n"),
        pod("m.service", "systemd-media")
    );
    assert_eq!(
        one("media.pod", "[Pod]\nPodName=media\n"),
        pod("media-pod.service", "media")
    );
    // A compose file is Compose's: it fails by itself on a taken name.
    for quiet in ["a.volume", "a.network", "a.image", "a.env", "compose.yaml"] {
        assert_eq!(one(quiet, ""), Vec::new(), "{quiet}");
    }
}

#[test]
fn a_quoted_value_is_read_as_podman_reads_it() {
    let one = |name: &str, text: &str| asked(&[quadlet(name, text)]);
    let container = |unit: &str, name: &str| vec![(unit.to_string(), false, name.to_string())];
    let pod = |unit: &str, name: &str| vec![(unit.to_string(), true, name.to_string())];
    assert_eq!(
        one("web.container", "[Container]\nContainerName=\"web\"\n"),
        container("web.service", "web")
    );
    assert_eq!(
        one("web.container", "[Container]\nContainerName=\"\"\n"),
        container("web.service", "systemd-web")
    );
    assert_eq!(
        one("media.pod", "[Pod]\nPodName=\"media\"\nServiceName=\"m\"\n"),
        pod("m.service", "media")
    );
    let files = [
        quadlet("shop.kube", "[Kube]\nYaml=\"shop.yaml\"\n"),
        quadlet("shop.yaml", "kind: Pod\nmetadata:\n  name: till\n"),
    ];
    assert_eq!(
        asked(&files),
        [("shop.service".to_string(), true, "till".to_string())]
    );
}

#[test]
fn a_name_systemd_fills_in_is_not_known() {
    let named = files::named(&[quadlet(
        "web.container",
        "[Container]\nContainerName=a-%H\n",
    )]);
    assert_eq!(named[0].name, "a-%H");
    assert!(!named[0].known());
}

#[test]
fn a_kube_file_asks_for_the_pods_of_its_yaml() {
    let files = [
        quadlet("shop.kube", "[Kube]\nYaml=./shop.yaml\n"),
        quadlet(
            "shop.yaml",
            "kind: Pod\nmetadata:\n  name: till\n---\nkind: Deployment\nmetadata:\n  name: web\n---\nkind: ConfigMap\nmetadata:\n  name: cfg\n",
        ),
    ];
    assert_eq!(
        asked(&files),
        [
            ("shop.service".to_string(), true, "till".to_string()),
            ("shop.service".to_string(), true, "web-pod".to_string()),
        ]
    );
}

#[test]
fn a_converted_file_says_which_project_it_came_from() {
    let text = format!(
        "[Unit]\nDescription={}\n\n[Container]\nImage=x\n",
        files::converted_description("db", "blog")
    );
    assert_eq!(files::converted_from(&text).as_deref(), Some("blog"));
    for other in ["My app", "App (beta)", "x (from )", ""] {
        let text = format!("[Unit]\nDescription={other}\n");
        assert_eq!(files::converted_from(&text), None, "{other}");
    }
}
