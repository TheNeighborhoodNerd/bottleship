#![allow(clippy::unwrap_used)]
use super::*;
use ghostship_proto::podman::PodMember;

fn pod(state: &str, unit: Option<&str>) -> Pod {
    Pod {
        id: "p1".to_owned(),
        name: "blog".to_owned(),
        state: state.to_owned(),
        infra_id: Some("infra".to_owned()),
        members: vec![
            PodMember {
                id: "a".to_owned(),
                name: "blog-web".to_owned(),
                state: "running".to_owned(),
            },
            PodMember {
                id: "b".to_owned(),
                name: "blog-cache".to_owned(),
                state: "running".to_owned(),
            },
        ],
        networks: Vec::new(),
        ports: Vec::new(),
        unit: unit.map(str::to_owned),
    }
}

fn all() -> Vec<String> {
    ["pods", "start", "stop", "restart", "remove"]
        .iter()
        .map(|w| (*w).to_owned())
        .collect()
}

#[test]
fn quadlet_pod_actions_go_through_systemd() {
    let quadlet = pod("Running", Some("blog-pod.service"));
    for action in [PodAction::Start, PodAction::Stop, PodAction::Restart] {
        assert_eq!(pod_refusal(&quadlet, action, &all(), None), None);
        assert_eq!(
            route(&quadlet, action),
            Route::Systemd("blog-pod.service".to_owned())
        );
    }
    assert!(
        pod_refusal(&quadlet, PodAction::Remove, &all(), None)
            .unwrap()
            .contains(".pod file")
    );
    assert_eq!(
        route(&pod("Running", None), PodAction::Stop),
        Route::Engine {
            remove: false,
            path: "pods/blog/stop".to_owned()
        }
    );
}

#[test]
fn pod_delete_lists_its_containers() {
    assert_eq!(
        members_to_go(&pod("Exited", None)),
        vec!["blog-web", "blog-cache"]
    );
    assert_eq!(
        pod_refusal(&pod("Exited", None), PodAction::Remove, &all(), None),
        None
    );
    assert_eq!(
        pod_refusal(&pod("Running", None), PodAction::Remove, &all(), None),
        Some("stop blog first".to_owned())
    );
}

#[test]
fn pods_need_their_words_and_spare_protected_members() {
    let only_stop = vec!["stop".to_owned()];
    assert!(
        pod_refusal(&pod("Running", None), PodAction::Stop, &only_stop, None)
            .unwrap()
            .contains("\"pods\"")
    );
    let no_restart = vec!["pods".to_owned(), "stop".to_owned()];
    assert!(
        pod_refusal(&pod("Running", None), PodAction::Restart, &no_restart, None)
            .unwrap()
            .contains("\"restart\"")
    );
    assert!(
        pod_refusal(
            &pod("Running", None),
            PodAction::Stop,
            &all(),
            Some("caddy")
        )
        .unwrap()
        .contains("protected")
    );
}

#[test]
fn unreadable_member_fails_closed() {
    let checked = vec![
        ("blog-web".to_owned(), Ok(false)),
        (
            "blog-infra".to_owned(),
            Err("there is no container called blog-infra".to_owned()),
        ),
    ];
    assert_eq!(
        protected_member("blog", &checked),
        Err("can't check blog-infra, so blog is not acted on".to_owned())
    );
    let fine = vec![
        ("blog-web".to_owned(), Ok(false)),
        ("blog-infra".to_owned(), Ok(false)),
    ];
    assert_eq!(protected_member("blog", &fine), Ok(None));
    let guarded = vec![
        ("blog-web".to_owned(), Ok(false)),
        ("caddy".to_owned(), Ok(true)),
    ];
    assert_eq!(
        protected_member("blog", &guarded),
        Ok(Some("caddy".to_owned()))
    );
}

#[test]
fn infra_container_is_checked_too() {
    let container: ghostship_proto::podman::PodmanContainer =
        serde_json::from_value(serde_json::json!({
            "id": "infra", "name": "blog-infra", "state": "running", "pod": "p1", "is_infra": true,
            "cid_file": null, "exit_code": 0, "restarts": 0, "ports": []
        }))
        .unwrap();
    assert_eq!(
        everyone(&pod("Running", None), &[container]),
        vec!["blog-web", "blog-cache", "blog-infra"]
    );
}

#[test]
fn podman_compose_unit_is_not_a_quadlet() {
    use ghostship_proto::podman::quadlet_unit;
    assert_eq!(quadlet_unit(Some("podman-compose@media.service")), None);
    assert_eq!(quadlet_unit(Some("web.service")), Some("web.service"));
    let target = crate::containers::Target {
        id: "0123456789abcdef".to_owned(),
        name: "media_web_1".to_owned(),
        images: Vec::new(),
        labels: [(
            "PODMAN_SYSTEMD_UNIT".to_owned(),
            "podman-compose@media.service".to_owned(),
        )]
        .into(),
    };
    assert!(
        !crate::containers::is_quadlet(&target),
        "compose containers act through the engine"
    );
}

#[test]
fn pod_unit_comes_from_its_label() {
    let pods = crate::libpod::parse_pods(
        br#"[{"Id": "p", "Name": "systemd-demo", "Status": "Running", "InfraId": "i",
             "Labels": {"PODMAN_SYSTEMD_UNIT": "demo-pod.service"}, "Containers": []},
            {"Id": "q", "Name": "media", "Status": "Running", "InfraId": "j",
             "Labels": {"PODMAN_SYSTEMD_UNIT": "podman-compose@media.service"}, "Containers": []}]"#,
        &[],
    )
    .unwrap();
    assert_eq!(pods[0].unit.as_deref(), Some("demo-pod.service"));
    assert_eq!(pods[1].unit, None);
}

/// Against a quadlet pod and the user's systemd:
/// `GHOSTSHIP_REAL_SOCKET=... GHOSTSHIP_REAL_BUS=... LIVE_POD=name cargo test -p ghostship-engine -- --ignored pod_live`.
#[tokio::test]
#[ignore = "needs a real quadlet pod"]
async fn pod_live_restart_through_systemd() {
    let socket = std::path::PathBuf::from(std::env::var("GHOSTSHIP_REAL_SOCKET").unwrap());
    let docker = crate::containers::connect(socket.to_str().unwrap()).unwrap();
    let bus = crate::systemd::connect(&std::env::var("GHOSTSHIP_REAL_BUS").unwrap())
        .await
        .unwrap();
    let name = std::env::var("LIVE_POD").unwrap();
    let found = pods(&socket)
        .await
        .unwrap()
        .into_iter()
        .find(|p| p.name == name)
        .unwrap();
    println!("{found:?}");
    assert!(found.unit.is_some());
    assert!(found.members.iter().all(|m| !m.name.ends_with("-infra")));
    act_on_pod(
        &docker,
        &socket,
        Some(&bus),
        &name,
        PodAction::Restart,
        &all(),
        "",
    )
    .await
    .unwrap();
    let refused = act_on_pod(
        &docker,
        &socket,
        Some(&bus),
        &name,
        PodAction::Remove,
        &all(),
        "",
    )
    .await;
    assert!(refused.unwrap_err().contains(".pod file"));
}

fn new_pod(name: &str, ports: &str) -> PodCreateRequest {
    PodCreateRequest {
        id: 1,
        at: 0,
        name: name.to_owned(),
        ports: ghostship_proto::podman::parse_pod_ports(ports).unwrap(),
    }
}

#[test]
fn pod_create_needs_pods_and_create() {
    let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    let asked = new_pod("media", "8080:80");
    assert!(create_refusal(&asked, &words(&["pods"])).is_some());
    assert!(create_refusal(&asked, &words(&["create"])).is_some());
    assert!(create_refusal(&asked, &words(&["pods", "create"])).is_none());
    assert!(create_refusal(&new_pod("-x", ""), &words(&["pods", "create"])).is_some());
    // A pod can't publish on one address: one that names any is refused.
    for address in ["127.0.0.1", ""] {
        let mut named = new_pod("media", "8080:80");
        named.ports[0].host_ip = Some(address.to_owned());
        assert!(create_refusal(&named, &words(&["pods", "create"])).is_some());
    }
}

#[test]
fn pod_create_body_is_libpods() {
    let body = create_body(&new_pod("media", "8080:80, 5353:53/udp"));
    assert_eq!(body["name"], "media");
    assert_eq!(body["portmappings"][0]["host_port"], 8080);
    assert_eq!(body["portmappings"][1]["protocol"], "udp");
}
