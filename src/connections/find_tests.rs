#![allow(clippy::unwrap_used)]
use super::*;

fn container(image: &str, state: &str, ports: &[&str]) -> Container {
    Container {
        oom_killed: false,
        pod: None,
        protected: false,
        labels: Vec::new(),
        name: "c".into(),
        image: image.into(),
        state: state.into(),
        status: String::new(),
        health: None,
        ports: ports.iter().map(ToString::to_string).collect(),
    }
}

fn machine(containers: Vec<Container>) -> MachineView {
    MachineView {
        id: "m1".into(),
        name: "nas".into(),
        hostname: "nas.lan".into(),
        reach: String::new(),
        containers,
    }
}

fn recognizers() -> Vec<Recognizer> {
    let make = |kind: &str, name: &str, images: &[&str], port: Option<u16>| Recognizer {
        kind: kind.into(),
        name: name.into(),
        needs_key: true,
        recognise_only: false,
        find: Find {
            images: images.iter().map(ToString::to_string).collect(),
            port,
            key_hint: String::new(),
        },
    };
    vec![
        make("sonarr", "Sonarr", &["linuxserver/sonarr"], Some(8989)),
        make("jellyfin", "Jellyfin", &["jellyfin/jellyfin"], Some(8096)),
        make("plex", "Plex", &["plexinc/pms-docker"], Some(32400)),
    ]
}

#[test]
fn ports_are_read_in_dockers_words_and_only_tcp() {
    let ports: Vec<String> = [
        "0.0.0.0:8096->8096/tcp",
        ":::8989->8989/tcp",
        "[::]:7000-7001->7000-7001/tcp",
        "127.0.0.1:9000->9000/tcp",
        "0.0.0.0:53->53/udp",
        "8080/tcp",
        "nonsense",
        "0.0.0.0:1-3->1-5/tcp",
        "0.0.0.0:0->0/tcp",
    ]
    .map(String::from)
    .to_vec();
    let found = published(&ports);
    let pairs: Vec<(u16, u16, bool)> = found
        .iter()
        .map(|p| (p.outside, p.inside, p.local_only))
        .collect();
    assert_eq!(
        pairs,
        vec![
            (8096, 8096, false),
            (8989, 8989, false),
            (7000, 7000, false),
            (7001, 7001, false),
            (9000, 9000, true),
        ]
    );
}

#[test]
fn an_exact_image_name_is_sure_and_gives_the_machines_address_and_port() {
    let m = machine(vec![container(
        "docker.io/linuxserver/sonarr:latest",
        "running",
        &["0.0.0.0:8989->8989/tcp"],
    )]);
    let found = apps(&[m], &recognizers(), &[], &[]);
    assert_eq!(found.apps.len(), 1);
    let app = &found.apps[0];
    assert_eq!((app.kind.as_str(), app.sure), ("sonarr", true));
    assert_eq!(app.address.as_deref(), Some("http://nas.lan:8989"));
}

#[test]
fn a_look_alike_image_is_not_the_app_and_a_port_alone_only_might_be() {
    let m = machine(vec![
        container(
            "someone/sonarr-exporter:1",
            "running",
            &["0.0.0.0:9707->9707/tcp"],
        ),
        container("mystery/thing", "running", &["0.0.0.0:32400->32400/tcp"]),
    ]);
    let found = apps(&[m], &recognizers(), &[], &[]);
    assert_eq!(found.apps.len(), 1, "{:?}", found.apps);
    assert_eq!(
        (found.apps[0].kind.as_str(), found.apps[0].sure),
        ("plex", false)
    );
}

#[test]
fn a_container_with_no_published_port_is_found_with_no_address() {
    let m = machine(vec![container(
        "jellyfin/jellyfin",
        "running",
        &["8096/tcp"],
    )]);
    let found = apps(&[m], &recognizers(), &[], &[]);
    assert_eq!(found.apps.len(), 1);
    assert_eq!(found.apps[0].address, None);
}

#[test]
fn a_port_only_on_the_machine_itself_says_so() {
    let m = machine(vec![container(
        "jellyfin/jellyfin",
        "running",
        &["127.0.0.1:8096->8096/tcp"],
    )]);
    let found = apps(&[m], &recognizers(), &[], &[]);
    assert!(found.apps[0].local_only);
}

#[test]
fn the_same_app_found_by_image_and_port_is_one_row() {
    let m = machine(vec![
        container("jellyfin/jellyfin", "running", &["0.0.0.0:8096->8096/tcp"]),
        container("other/proxy", "running", &["0.0.0.0:8096->8096/tcp"]),
    ]);
    let found = apps(&[m], &recognizers(), &[], &[]);
    assert_eq!(found.apps.len(), 1, "{:?}", found.apps);
    assert!(found.apps[0].sure);
}

#[test]
fn an_app_already_connected_is_not_offered_and_a_hidden_one_is_set_aside() {
    let m = machine(vec![
        container("jellyfin/jellyfin", "running", &["0.0.0.0:8096->8096/tcp"]),
        container("linuxserver/sonarr", "running", &["0.0.0.0:8989->8989/tcp"]),
    ]);
    let existing = vec!["http://NAS.lan:8096/".to_string()];
    let hidden = vec![(
        "m1".to_string(),
        "sonarr".to_string(),
        "nas.lan:8989".to_string(),
    )];
    let found = apps(&[m], &recognizers(), &existing, &hidden);
    assert!(found.apps.is_empty(), "{:?}", found.apps);
    assert_eq!(found.hidden.len(), 1);
}

#[test]
fn stopped_containers_are_not_found_and_an_odd_hostname_gives_no_address() {
    let stopped = machine(vec![container(
        "jellyfin/jellyfin",
        "exited",
        &["0.0.0.0:8096->8096/tcp"],
    )]);
    assert!(apps(&[stopped], &recognizers(), &[], &[]).apps.is_empty());
    let mut odd = machine(vec![container(
        "jellyfin/jellyfin",
        "running",
        &["0.0.0.0:8096->8096/tcp"],
    )]);
    odd.hostname = "evil.example/x?y=".into();
    let found = apps(&[odd], &recognizers(), &[], &[]);
    assert_eq!(found.apps[0].address, None);
}

#[test]
fn two_hundred_containers_on_ten_machines_are_read_at_once() {
    let machines: Vec<MachineView> = (0..10)
        .map(|n| MachineView {
            id: format!("m{n}"),
            name: format!("box{n}"),
            hostname: format!("box{n}.lan"),
            reach: String::new(),
            containers: (0..20)
                .map(|c| {
                    container(
                        &format!("img/{c}"),
                        "running",
                        &[&format!("0.0.0.0:{}->80/tcp", 9000 + c)],
                    )
                })
                .collect(),
        })
        .collect();
    assert!(apps(&machines, &recognizers(), &[], &[]).apps.is_empty());
}

/// An address the admin gave for reaching a machine's apps starts what is
/// suggested, in place of the name the machine gave itself.
#[test]
fn a_given_address_replaces_the_machines_own_name() {
    let mut m = machine(vec![container(
        "docker.io/linuxserver/sonarr:latest",
        "running",
        &["0.0.0.0:8989->8989/tcp"],
    )]);
    m.reach = "192.168.1.20".to_string();
    let found = apps(&[m], &recognizers(), &[], &[]);
    assert_eq!(
        found.apps[0].address.as_deref(),
        Some("http://192.168.1.20:8989")
    );
}

#[test]
fn apps_sharing_a_port_are_one_row_and_none_is_guessed_that_cannot_be_connected() {
    let make = |kind: &str, port: u16, recognise_only: bool| Recognizer {
        kind: kind.into(),
        name: kind.to_uppercase(),
        needs_key: false,
        recognise_only,
        find: Find {
            images: Vec::new(),
            port: Some(port),
            key_hint: String::new(),
        },
    };
    let apps_known = [
        make("one", 8080, false),
        make("two", 8080, false),
        make("watched", 3000, true),
    ];
    let m = machine(vec![container(
        "mystery/thing",
        "running",
        &["0.0.0.0:8080->8080/tcp", "0.0.0.0:3000->3000/tcp"],
    )]);
    let found = apps(std::slice::from_ref(&m), &apps_known, &[], &[]);
    assert_eq!(found.apps.len(), 1, "{:?}", found.apps);
    assert_eq!(found.apps[0].name, "ONE");
    assert_eq!(found.apps[0].others, ["TWO"]);
    assert_eq!(
        add_link("/add", &found.apps[0]),
        "/add?address=http%3A%2F%2Fnas.lan%3A8080#connection-form"
    );
    // Hidden as the second of them: the row stays hidden, under that name.
    let hidden = vec![(
        "m1".to_string(),
        "two".to_string(),
        "nas.lan:8080".to_string(),
    )];
    let found = apps(&[m], &apps_known, &[], &hidden);
    assert!(found.apps.is_empty(), "{:?}", found.apps);
    assert_eq!(found.hidden[0].kind, "two");
}
