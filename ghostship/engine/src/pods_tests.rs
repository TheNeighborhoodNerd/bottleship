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

fn listed(name: &str) -> ghostship_proto::Container {
    ghostship_proto::Container {
        oom_killed: false,
        pod: None,
        protected: false,
        labels: Vec::new(),
        name: name.to_owned(),
        image: String::new(),
        state: "running".to_owned(),
        status: String::new(),
        health: None,
        ports: Vec::new(),
    }
}

const TWO_IN_A_POD: &str = r#"[
    {"Id": "1", "Names": ["blog-infra"], "State": "running", "PodName": "blog", "IsInfra": true},
    {"Id": "2", "Names": ["blog-web"], "State": "running", "PodName": "blog", "IsInfra": false},
    {"Id": "3", "Names": ["music"], "State": "running", "PodName": "", "IsInfra": false}
]"#;

#[test]
fn the_list_names_each_containers_pod_and_leaves_the_infra_container_out() {
    let mut names = PodNames::default();
    let mut list = vec![listed("blog-infra"), listed("blog-web"), listed("music")];
    // Before Podman has said anything, the list is as it always was.
    names.fill(&mut list);
    assert_eq!(list.len(), 3);
    assert!(list.iter().all(|container| container.pod.is_none()));

    names.learn(&libpod::parse_containers(TWO_IN_A_POD.as_bytes()).unwrap());
    names.fill(&mut list);
    let said: Vec<_> = list
        .iter()
        .map(|container| (container.name.as_str(), container.pod.as_deref()))
        .collect();
    assert_eq!(said, [("blog-web", Some("blog")), ("music", None)]);
}

#[test]
fn a_gone_container_keeps_its_pod_and_one_made_again_outside_it_does_not() {
    let mut names = PodNames::default();
    names.learn(&libpod::parse_containers(TWO_IN_A_POD.as_bytes()).unwrap());
    // Its unit is stopped: Podman doesn't list it, Bottleship still does.
    names.learn(&[]);
    assert_eq!(names.of("blog-web").map(String::as_str), Some("blog"));
    let alone = TWO_IN_A_POD.replace("\"PodName\": \"blog\"", "\"PodName\": \"\"");
    names.learn(&libpod::parse_containers(alone.as_bytes()).unwrap());
    assert_eq!(names.of("blog-web"), None);
}

/// An engine that gives `answer` to everyone, and how often it was asked.
fn engine(
    answer: String,
) -> (
    std::path::PathBuf,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let socket = std::env::temp_dir().join(format!(
        "gs-pods-{}-{}.sock",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_file(&socket);
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let asked = std::sync::Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::Relaxed);
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request).await;
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    (socket, asked)
}

fn answer(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[tokio::test]
async fn docker_is_asked_for_pods_once_and_podman_every_round() {
    use std::sync::atomic::Ordering;
    let (socket, asked) = engine(answer("404 Not Found", "{\"message\":\"page not found\"}"));
    let mut names = PodNames::default();
    names.refresh(&socket).await;
    names.refresh(&socket).await;
    assert_eq!(asked.load(Ordering::Relaxed), 1);
    std::fs::remove_file(&socket).unwrap();

    let (socket, asked) = engine(answer("200 OK", TWO_IN_A_POD));
    let mut names = PodNames::default();
    names.refresh(&socket).await;
    names.refresh(&socket).await;
    assert_eq!(asked.load(Ordering::Relaxed), 2);
    assert_eq!(names.of("blog-web").map(String::as_str), Some("blog"));
    // One round without an answer changes nothing.
    std::fs::remove_file(&socket).unwrap();
    names.refresh(&socket).await;
    assert_eq!(names.of("blog-web").map(String::as_str), Some("blog"));
}

#[test]
fn a_slow_podman_is_logged_once_and_again_when_it_is_over() {
    let mut names = PodNames::default();
    assert_eq!(names.answered(true), None);
    let slow = names.answered(false).unwrap();
    assert!(slow.contains("unhealthy"), "{slow}");
    assert_eq!(names.answered(false), None);
    let over = names.answered(true).unwrap();
    assert_ne!(over, slow);
    assert_eq!(names.answered(true), None);
    assert_eq!(names.answered(false), Some(slow));
}

#[tokio::test]
async fn podmans_health_checks_reach_the_list() {
    // As Podman 5.4 answers: the health is the status, or it is empty.
    let body = r#"[
        {"Id": "1", "Names": ["web"], "State": "running", "Status": "unhealthy"},
        {"Id": "2", "Names": ["off"], "State": "exited", "Status": "unhealthy"},
        {"Id": "3", "Names": ["db"], "State": "running", "Status": "healthy"},
        {"Id": "4", "Names": ["plain"], "State": "running", "Status": ""},
        {"Id": "5", "Names": ["odd"], "State": "running", "Status": "Up 2 hours"}
    ]"#;
    let (socket, _) = engine(answer("200 OK", body));
    let mut names = PodNames::default();
    names.refresh(&socket).await;
    std::fs::remove_file(&socket).unwrap();
    let mut list: Vec<_> = ["web", "off", "db", "plain", "odd"].map(listed).into();
    list[1].state = "exited".to_owned();
    // What the list itself said stays.
    list[2].health = Some("starting".to_owned());
    names.fill(&mut list);
    let said: Vec<_> = list.iter().map(|one| one.health.as_deref()).collect();
    assert_eq!(
        said,
        [Some("unhealthy"), None, Some("starting"), None, None]
    );
}
