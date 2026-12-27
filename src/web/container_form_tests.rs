#![allow(clippy::unwrap_used)]

use super::*;
use ghostship_proto::inspect::{DetailMount, EnvVar, PortLine};

fn details() -> ContainerDetails {
    ContainerDetails {
        name: "web".into(),
        image: "docker.io/library/nginx:1.27".into(),
        command: vec!["nginx".into(), "-g".into(), "daemon off;".into()],
        restart_policy: "always".into(),
        env: vec![
            EnvVar {
                name: "TZ".into(),
                value: Some("UTC".into()),
            },
            EnvVar {
                name: "API_TOKEN".into(),
                value: None,
            },
        ],
        ports: vec![PortLine {
            container_port: 80,
            protocol: "tcp".into(),
            host_ip: String::new(),
            host_port: Some(8080),
        }],
        mounts: vec![DetailMount {
            mount: ghostship_proto::inventory::Mount {
                kind: "volume".into(),
                source: "web-data".into(),
                target: "/data".into(),
                read_only: true,
                socket: false,
            },
            mode: String::new(),
        }],
        labels: vec![
            ("app".into(), Some("web".into())),
            ("db.password".into(), None),
        ],
        nano_cpus: 1_500_000_000,
        ..ContainerDetails::default()
    }
}

#[test]
fn duplicate_fills_the_form_without_hidden_values() {
    let form = Fields::from_details(&details(), false);
    assert_eq!(form.env, "TZ=UTC\nAPI_TOKEN");
    assert_eq!(form.ports, "8080:80/tcp");
    assert_eq!(form.binds, "web-data:/data:ro");
    // A hidden label is left out, never shown as "hidden".
    assert_eq!(form.labels, "app=web");
    assert_eq!(form.command, "nginx -g \"daemon off;\"");
    assert_eq!(form.cpus, "1.5");
    // And it reads back into the same settings, the hidden value kept.
    let spec = form.spec().unwrap();
    assert_eq!(spec.command, ["nginx", "-g", "daemon off;"]);
    assert_eq!(spec.env[1].value, None);
    assert_eq!(spec.nano_cpus, 1_500_000_000);
    assert_eq!(spec.restart_policy, "always");
}

#[test]
fn form_text_comes_back_through_hidden_fields() {
    let form = Fields {
        name: "web".into(),
        image: "nginx:1".into(),
        env: "A=1\nB=two words".into(),
        privileged: true,
        start: true,
        ..Fields::default()
    };
    let hidden = form.hidden().into_string();
    let body: String = hidden
        .split("<input")
        .filter_map(|input| {
            let name = input.split("name=\"").nth(1)?.split('"').next()?;
            let value = input.split("value=\"").nth(1)?.split('"').next()?;
            Some(format!(
                "{name}={}&",
                crate::web::form::percent_encode(&value.replace("&#10;", "\n"))
            ))
        })
        .collect();
    let back = Fields::from_answers(&FormAnswers::parse(&body));
    assert_eq!(back.name, "web");
    assert!(back.privileged && back.start && !back.pull);
}

#[test]
fn bad_form_text_says_which_field() {
    let form = Fields {
        name: "web".into(),
        image: "nginx:1".into(),
        memory: "lots".into(),
        ..Fields::default()
    };
    assert_eq!(form.spec().unwrap_err(), words::FORM_BAD_MEMORY);
}

#[test]
fn a_port_is_written_with_its_address_and_reads_back() {
    let line = |host_ip: &str, host_port| PortLine {
        container_port: 80,
        protocol: "tcp".into(),
        host_ip: host_ip.into(),
        host_port: Some(host_port),
    };
    let written = |ports, podman| {
        let details = ContainerDetails { ports, ..details() };
        Fields::from_details(&details, podman)
    };
    // Docker lists a port on every address once for IPv4 and once for IPv6.
    let every = vec![
        line("0.0.0.0", 8080),
        line("0.0.0.0", 9090),
        line("::", 8080),
        line("::", 9090),
    ];
    assert_eq!(written(every, false).ports, "8080:80/tcp\n9090:80/tcp");
    // One container port, several addresses: each stays.
    let own = vec![
        line("127.0.0.1", 8080),
        line("192.0.2.10", 9090),
        line("::1", 8080),
    ];
    let form = written(own, false);
    assert_eq!(
        form.ports,
        "127.0.0.1:8080:80/tcp\n192.0.2.10:9090:80/tcp\n[::1]:8080:80/tcp"
    );
    let read: Vec<_> = form
        .spec()
        .unwrap()
        .ports
        .into_iter()
        .map(|port| (port.host_ip.unwrap(), port.host_port))
        .collect();
    let said = |ip: &str, port| (ip.to_string(), port);
    assert_eq!(
        read,
        [
            said("127.0.0.1", 8080),
            said("192.0.2.10", 9090),
            said("::1", 8080)
        ]
    );
    // IPv4 alone is not every address on Docker; on Podman it is how every
    // address is listed.
    let four = || vec![line("0.0.0.0", 8080)];
    assert_eq!(written(four(), false).ports, "0.0.0.0:8080:80/tcp");
    assert_eq!(written(four(), true).ports, "8080:80/tcp");
    // What isn't an address is refused, not dropped.
    assert!(ghostship_proto::create::parse_ports("home:8080:80").is_none());
    assert!(ghostship_proto::podman::parse_pod_ports("127.0.0.1:8080:80").is_none());
}

#[test]
fn a_port_without_a_fixed_number_is_written_with_0_and_not_saved() {
    let details = ContainerDetails {
        ports: vec![PortLine {
            container_port: 80,
            protocol: "tcp".into(),
            host_ip: "127.0.0.1".into(),
            host_port: Some(0),
        }],
        ..details()
    };
    let form = Fields::from_details(&details, false);
    assert_eq!(form.ports, "127.0.0.1:0:80/tcp");
    assert_eq!(form.spec().unwrap_err(), words::FORM_PORTS_BAD);
}

#[test]
fn the_form_says_that_it_shows_addresses() {
    let hidden = Fields::default().hidden().into_string();
    assert!(
        hidden.contains(r#"name="addresses" value="shown""#),
        "{hidden}"
    );
    assert!(from_this_form(&FormAnswers::parse("addresses=shown")));
    assert!(!from_this_form(&FormAnswers::parse("ports=8080%3A80")));
}

#[test]
fn only_what_was_typed_over_counts_as_changed() {
    let was = Fields {
        image: "nginx:1".into(),
        command: "sh -c \"a\nb\"".into(),
        env: "A=1\nTOKEN".into(),
        restart_policy: String::new(),
        ..Fields::default()
    };
    // As a browser sends the same text back.
    let mut now = was.clone();
    now.command = "sh -c \"ab\"".into();
    now.env = "A=1\r\nTOKEN\r\n".into();
    now.restart_policy = "no".into();
    assert!(
        now.changed_from(&was).is_empty(),
        "{:?}",
        now.changed_from(&was)
    );
    now.image = "nginx:2".into();
    now.privileged = true;
    now.hostname = "web".into();
    assert_eq!(now.changed_from(&was), ["image", "hostname", "privileged"]);
    // Every name is one Ghostship knows.
    let all = Fields {
        image: "x".into(),
        command: "x".into(),
        entrypoint: "x".into(),
        ports: "x".into(),
        binds: "x".into(),
        env: "x".into(),
        labels: "x".into(),
        restart_policy: "always".into(),
        networks: "x".into(),
        hostname: "x".into(),
        memory: "x".into(),
        cpus: "x".into(),
        devices: "x".into(),
        cap_add: "x".into(),
        privileged: true,
        ..Fields::default()
    };
    assert_eq!(all.changed_from(&Fields::default()).len(), 15);
}

#[test]
fn a_value_of_several_lines_is_left_to_be_kept() {
    let several = "one\ntwo".to_string();
    let found = ContainerDetails {
        env: vec![EnvVar {
            name: "KEY".into(),
            value: Some(several.clone()),
        }],
        labels: vec![("note".into(), Some(several))],
        ..details()
    };
    let fields = Fields::from_details(&found, false);
    assert_eq!(fields.env, "KEY");
    assert_eq!(fields.labels, "");
}

#[test]
fn a_cut_value_is_left_to_be_kept() {
    let cut = "a".repeat(ghostship_proto::inspect::MAX_VALUE);
    let found = ContainerDetails {
        env: vec![EnvVar {
            name: "LONG".into(),
            value: Some(cut.clone()),
        }],
        labels: vec![("note".into(), Some(cut))],
        ..details()
    };
    let fields = Fields::from_details(&found, false);
    assert_eq!(fields.env, "LONG");
    assert_eq!(fields.labels, "");
}

/// What the website gets: Ghostship's details through its own cleaning.
fn as_shown() -> ContainerDetails {
    let var = |name: &str, value: &str| EnvVar {
        name: name.into(),
        value: Some(value.into()),
    };
    crate::machines::asks::cleaned(ContainerDetails {
        command: vec!["run".into(), "postgres://u:secretword@db.example/x".into()],
        env: vec![
            var("TZ", "UTC"),
            var("LINK", "Server=db;password=secretword"),
            var("LONG", &"a".repeat(400)),
        ],
        labels: vec![
            ("app".into(), Some("web".into())),
            ("rule".into(), Some("b".repeat(400))),
        ],
        ports: vec![PortLine {
            container_port: 90,
            protocol: "tcp".into(),
            host_ip: "127.0.0.1".into(),
            host_port: Some(0),
        }],
        ..details()
    })
}

fn edit_form() -> Fields {
    Fields::for_edit(&as_shown(), false)
}

#[test]
fn what_is_not_shown_whole_is_named_and_never_filled_in() {
    let form = edit_form();
    assert_eq!(form.env, "TZ=UTC\nLINK\nLONG");
    assert_eq!(form.labels, "app=web\nrule");
    assert_eq!(form.command, "");
    assert!(form.command_shown.starts_with("run postgres://"));
    assert!(!form.command_shown.contains("secretword"));
    let edit = form.edit(&form).unwrap();
    assert!(edit.changed.is_empty(), "{:?}", edit.changed);
    assert!(edit.removed.is_empty());
    assert!(edit.spec.env.is_empty() && edit.spec.labels.is_empty());
}

#[test]
fn only_the_items_that_changed_are_sent() {
    let was = edit_form();
    let mut now = was.clone();
    now.env = "TZ=Europe/Paris\nLINK\nLONG\nNEW=1".into();
    now.labels = "rule\nmine=yes".into();
    let edit = now.edit(&was).unwrap();
    assert_eq!(edit.changed, ["env", "labels"]);
    let sent: Vec<_> = edit
        .spec
        .env
        .iter()
        .map(|setting| setting.name.as_str())
        .collect();
    assert_eq!(sent, ["TZ", "NEW"]);
    assert!(edit.removed.env.is_empty());
    assert_eq!(edit.spec.labels, [("mine".to_string(), "yes".to_string())]);
    assert_eq!(edit.removed.labels, ["app"]);
}

#[test]
fn a_port_or_folder_left_alone_is_not_sent() {
    let was = edit_form();
    assert_eq!(was.ports, "127.0.0.1:0:90/tcp");
    let mut now = was.clone();
    now.ports = "127.0.0.1:0:90/tcp\n8080:80".into();
    now.binds = "/srv/b:/b".into();
    let edit = now.edit(&was).unwrap();
    assert_eq!(edit.changed, ["ports", "binds"]);
    assert_eq!(edit.spec.ports.len(), 1);
    assert_eq!(edit.spec.ports[0].host_port, 8080);
    assert!(edit.removed.ports.is_empty());
    assert_eq!(edit.removed.binds[0].target, "/data");
    // Taking the unnumbered one away names it.
    now.ports = String::new();
    assert_eq!(now.edit(&was).unwrap().removed.ports[0].host_port, 0);
}

#[test]
fn a_typed_program_is_sent_as_it_is() {
    let was = edit_form();
    let mut now = was.clone();
    now.command = "serve --port 80".into();
    let edit = now.edit(&was).unwrap();
    assert_eq!(edit.changed, ["command"]);
    assert_eq!(edit.spec.command, ["serve", "--port", "80"]);
}

#[test]
fn a_name_alone_or_twice_is_said() {
    let was = edit_form();
    let mut now = was.clone();
    now.env = "TZ=UTC\nLINK\nLONG\nNEW".into();
    assert_eq!(now.edit(&was).unwrap_err(), words::FORM_NAME_ALONE);
    now.env = "TZ=UTC\nTZ=1\nLINK\nLONG".into();
    assert_eq!(now.edit(&was).unwrap_err(), words::FORM_TWICE);
}

#[test]
fn what_has_to_be_typed_again_goes_with_the_form() {
    let mut shown = as_shown();
    shown.retype = vec!["env:DB_PASSWORD".into(), "health check".into()];
    let form = Fields::for_edit(&shown, false);
    assert_eq!(form.retype, "env:DB_PASSWORD\nhealth check");
    let hidden = form.was_hidden().into_string();
    assert!(hidden.contains("name=\"was.retype\""), "{hidden}");
}
