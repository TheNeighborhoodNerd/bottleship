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
