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
    let form = Fields::from_details(&details());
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
