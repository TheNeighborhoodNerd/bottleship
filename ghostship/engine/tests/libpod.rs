//! Podman's own API, read from made-up answers shaped like Podman 6.2's
//! (C5 task 1b). Portainer, reading only the Docker API, lists a pod's infra
//! container as an app and gives every member the pod's port; these tests
//! pin that ours does not.
#![allow(clippy::unwrap_used)]

use ghostship_engine::libpod;

const CONTAINERS: &str = r#"[
 {"Id":"aaa1","Names":["web"],"State":"running","Pod":"","PodName":"","IsInfra":false,
  "CIDFile":"","ExitCode":0,"Restarts":0,
  "Ports":[{"host_ip":"","container_port":80,"host_port":8080,"range":1,"protocol":"tcp"}]},
 {"Id":"bbb1","Names":["blog-infra"],"State":"running","Pod":"pod1","PodName":"blog","IsInfra":true,
  "CIDFile":"","ExitCode":0,"Restarts":0,
  "Ports":[{"host_ip":"192.0.2.10","container_port":80,"host_port":8081,"range":1,"protocol":"tcp"}]},
 {"Id":"bbb2","Names":["blog-web"],"State":"running","Pod":"pod1","PodName":"blog","IsInfra":false,
  "CIDFile":"","ExitCode":0,"Restarts":2,
  "Ports":[{"host_ip":"192.0.2.10","container_port":80,"host_port":8081,"range":1,"protocol":"tcp"}]},
 {"Id":"ccc1","Names":["media"],"State":"exited","Pod":"","PodName":"","IsInfra":false,
  "CIDFile":"/run/media.cid","ExitCode":137,"Restarts":0,"Ports":null}
]"#;

const PODS: &str = r#"[
 {"Id":"pod1","Name":"blog","Status":"Running","InfraId":"bbb1","Networks":["studynet"],
  "Containers":[{"Id":"bbb1","Names":"blog-infra","Status":"running"},
                {"Id":"bbb2","Names":"blog-web","Status":"running"}]}
]"#;

const INFO: &str = r#"{"host":{"security":{"rootless":true},"cgroupVersion":"v2",
 "distribution":{"distribution":"debian","version":"13"},"kernel":"6.12.0-example"},
 "store":{"graphDriverName":"overlay"},"version":{"Version":"5.4.2"}}"#;

const DF: &str = r#"{"ImagesSize":300,
 "Images":[{"Size":100},{"Size":200}],
 "Containers":[{"RWSize":10,"Size":110},{"RWSize":5,"Size":205}],
 "Volumes":[{"VolumeName":"cache-data","Size":42}]}"#;

const EVENTS: &str = concat!(
    r#"{"Type":"pod","Action":"create","Actor":{"ID":"pod1","Attributes":{"name":"blog"}},"time":1797199600}"#,
    "\n",
    r#"{"Type":"container","Action":"init","Actor":{"ID":"bbb2","Attributes":{"name":"blog-web","podId":"pod1"}},"time":1797199601}"#,
    "\n\n",
    r#"{"Type":"system","Action":"refresh","Actor":{"ID":"","Attributes":{}},"time":1797199602}"#,
    "\n",
    r#"{"Type":"container","Action":"brand-new-thing","Actor":{"ID":"aaa1","Attributes":{"name":"web","podId":""}},"time":1797199603}"#,
    "\n"
);

#[test]
fn pods_are_read_from_libpod() {
    let containers = libpod::parse_containers(CONTAINERS.as_bytes()).unwrap();
    let pods = libpod::parse_pods(PODS.as_bytes(), &containers).unwrap();
    assert_eq!(pods.len(), 1);
    assert_eq!(pods[0].name, "blog");
    assert_eq!(pods[0].infra_id.as_deref(), Some("bbb1"));
    assert_eq!(pods[0].networks, ["studynet"]);
    let web = containers.iter().find(|c| c.name == "blog-web").unwrap();
    assert_eq!(web.pod.as_deref(), Some("blog"));
    assert_eq!(web.restarts, 2);
}

#[test]
fn infra_container_is_not_listed_as_an_app() {
    let containers = libpod::parse_containers(CONTAINERS.as_bytes()).unwrap();
    let apps: Vec<&str> = libpod::apps(&containers).map(|c| c.name.as_str()).collect();
    assert_eq!(apps, ["web", "blog-web", "media"]);
    let pods = libpod::parse_pods(PODS.as_bytes(), &containers).unwrap();
    let members: Vec<&str> = pods[0].members.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(members, ["blog-web"]);
}

#[test]
fn pod_port_belongs_to_the_pod() {
    let containers = libpod::parse_containers(CONTAINERS.as_bytes()).unwrap();
    let pods = libpod::parse_pods(PODS.as_bytes(), &containers).unwrap();
    assert_eq!(pods[0].ports.len(), 1);
    assert_eq!(pods[0].ports[0].host_port, 8081);
    assert_eq!(pods[0].ports[0].host_ip, "192.0.2.10");
    let member = containers.iter().find(|c| c.name == "blog-web").unwrap();
    assert!(
        member.ports.is_empty(),
        "a member must not claim the pod's port"
    );
    let web = containers.iter().find(|c| c.name == "web").unwrap();
    assert_eq!(web.ports[0].host_port, 8080);
}

#[test]
fn quadlet_hint_and_exit_code_are_kept() {
    let containers = libpod::parse_containers(CONTAINERS.as_bytes()).unwrap();
    let media = containers.iter().find(|c| c.name == "media").unwrap();
    assert_eq!(media.cid_file.as_deref(), Some("/run/media.cid"));
    assert_eq!(media.exit_code, 137);
    assert!(media.ports.is_empty());
    let web = containers.iter().find(|c| c.name == "web").unwrap();
    assert_eq!(web.cid_file, None);
}

#[test]
fn engine_says_podman_and_rootless() {
    let info = libpod::parse_info(INFO.as_bytes()).unwrap();
    assert_eq!(info.engine, "podman");
    assert!(info.rootless);
    assert_eq!(info.cgroup_version, "v2");
    assert_eq!(info.version, "5.4.2");
    assert_eq!(info.storage_driver, "overlay");
    assert_eq!(info.os, "debian 13");
}

#[test]
fn disk_use_adds_up_by_kind() {
    let used = libpod::parse_disk_use(DF.as_bytes()).unwrap();
    assert_eq!((used.images, used.images_bytes), (2, 300));
    assert_eq!((used.containers, used.containers_bytes), (2, 15));
    assert_eq!((used.volumes, used.volumes_bytes), (1, 42));
}

#[test]
fn unknown_podman_event_is_kept_not_dropped() {
    let events = libpod::parse_events(EVENTS.as_bytes()).unwrap();
    assert_eq!(events.len(), 4, "blank lines skipped, nothing else dropped");
    assert_eq!(
        (events[0].kind.as_str(), events[0].action.as_str()),
        ("pod", "create")
    );
    assert_eq!(events[1].pod_id.as_deref(), Some("pod1"));
    assert_eq!(events[1].name.as_deref(), Some("blog-web"));
    assert_eq!(
        (events[2].kind.as_str(), events[2].action.as_str()),
        ("system", "refresh")
    );
    assert_eq!(events[2].name, None);
    assert_eq!(events[3].action, "brand-new-thing");
    assert_eq!(events[3].pod_id, None);
}

#[test]
fn bad_answers_are_errors_not_panics() {
    assert!(libpod::parse_containers(b"not json").is_err());
    assert!(libpod::parse_pods(b"{}", &[]).is_err());
    assert!(libpod::parse_info(b"[]").is_err());
    assert!(libpod::parse_events(b"{\"Type\":").is_err());
}

#[test]
fn paths_stay_on_the_libpod_api() {
    assert_eq!(libpod::address("/pods/json"), "/v4.0.0/libpod/pods/json");
    assert!(libpod::address("http://example.com/x").starts_with("/v4.0.0/libpod/"));
}

/// Live check against a real Podman socket, never run by default:
/// `LIBPOD_SOCKET=/path/to/podman.sock cargo test -p ghostship-engine -- --ignored live`.
/// Use a test engine with made-up containers, not a machine's real one.
#[tokio::test]
#[ignore = "needs a real Podman socket in LIBPOD_SOCKET"]
async fn live_libpod_answers_parse() {
    let socket = std::env::var("LIBPOD_SOCKET").unwrap();
    let socket = std::path::Path::new(&socket);
    let containers = libpod::parse_containers(
        &libpod::get(socket, "/containers/json?all=true")
            .await
            .unwrap(),
    )
    .unwrap();
    let pods = libpod::parse_pods(
        &libpod::get(socket, "/pods/json").await.unwrap(),
        &containers,
    )
    .unwrap();
    let info = libpod::parse_info(&libpod::get(socket, "/info").await.unwrap()).unwrap();
    let used = libpod::parse_disk_use(&libpod::get(socket, "/system/df").await.unwrap()).unwrap();
    let events = libpod::parse_events(
        &libpod::get(socket, "/events?stream=false&since=30m")
            .await
            .unwrap(),
    )
    .unwrap();
    println!(
        "containers {} (apps {}), pods {:?}, engine {} {} rootless {}, images {}, events {}",
        containers.len(),
        libpod::apps(&containers).count(),
        pods.iter()
            .map(|p| (&p.name, p.members.len(), p.ports.len()))
            .collect::<Vec<_>>(),
        info.engine,
        info.version,
        info.rootless,
        used.images,
        events.len()
    );
    assert!(!info.version.is_empty());
    assert!(libpod::get(socket, "/no/such/thing").await.is_err());
}
