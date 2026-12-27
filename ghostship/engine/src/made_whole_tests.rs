#![allow(clippy::unwrap_used)]
use super::*;
use serde_json::json;

/// Podman's own inspect of a container as `podman run` leaves it.
fn plain() -> Value {
    json!({
        "BoundingCaps": ["CAP_CHOWN", "CAP_NET_ADMIN"],
        "Config": {
            "Env": ["PATH=/bin", "A=1", "HOSTNAME=web"],
            "Labels": {"app": "web"},
            "StopSignal": "SIGTERM", "StopTimeout": 10, "WorkingDir": "/",
            "Healthcheck": {"Test": ["CMD-SHELL", "true"]}
        },
        "HostConfig": {
            "CapAdd": ["CAP_NET_ADMIN"],
            "PidsLimit": 2048, "ShmSize": 65536000, "OomScoreAdj": 0,
            "LogConfig": {"Type": "journald", "Tag": "", "Size": "-1B"},
            "RestartPolicy": {"Name": "no", "MaximumRetryCount": 0},
            "Tmpfs": {"/run/x": "rw,nosuid"},
            "ExtraHosts": ["db:192.0.2.9"],
            "Ulimits": [
                {"Name": "RLIMIT_NOFILE", "Soft": 524288, "Hard": 524288},
                {"Name": "RLIMIT_NPROC", "Soft": 11672, "Hard": 11672}
            ]
        }
    })
}

fn asked() -> ContainerCreateBody {
    ContainerCreateBody {
        env: Some(vec!["A=1".into()]),
        labels: Some([("app".to_string(), "web".to_string())].into()),
        ..ContainerCreateBody::default()
    }
}

fn judged(old: &Value, new: &Value, changed: &[&str], own: &[&str]) -> Result<(), String> {
    let changed: Vec<String> = changed.iter().map(|c| (*c).to_string()).collect();
    let set = Unreported {
        ulimits: own
            .iter()
            .map(|name| ((*name).to_string(), (0, 0)))
            .collect(),
        ..Unreported::default()
    };
    made_whole(old, new, &asked(), &changed, &set)
}

#[test]
fn the_same_container_again_is_whole() {
    assert_eq!(judged(&plain(), &plain(), &[], &["nofile"]), Ok(()));
}

#[test]
fn a_limit_somebody_set_has_to_be_there() {
    let mut old = plain();
    old["HostConfig"]["Ulimits"][0] = json!({"Name": "RLIMIT_NOFILE", "Soft": 512, "Hard": 512});
    let why = judged(&old, &plain(), &[], &["nofile"]).unwrap_err();
    assert!(why.contains("the nofile limit"), "{why}");
    assert!(!why.contains("512"), "{why}");
    // Nobody set it: what the engine gives by default may have changed.
    assert_eq!(judged(&old, &plain(), &[], &[]), Ok(()));
    // Any other limit is there only because somebody set it.
    old = plain();
    old["HostConfig"]["Ulimits"] = json!([{"Name": "RLIMIT_CORE", "Soft": 0, "Hard": 0}]);
    let why = judged(&old, &plain(), &[], &[]).unwrap_err();
    assert!(why.contains("core"), "{why}");
}

#[test]
fn what_is_missing_is_named() {
    let changes: [(&str, Value, &str); 7] = [
        ("/HostConfig/PidsLimit", json!(64), "process limit"),
        ("/HostConfig/ShmSize", json!(1), "shared memory"),
        (
            "/HostConfig/ExtraHosts",
            json!(["a:192.0.2.1"]),
            "extra hosts",
        ),
        ("/HostConfig/Tmpfs", json!({"/run/y": ""}), "tmpfs"),
        ("/Config/Env", json!(["PATH=/bin"]), "the variable A"),
        ("/Config/Labels", json!({}), "the label app"),
        ("/BoundingCaps", json!(["CAP_CHOWN"]), "capabilities"),
    ];
    for (at, value, words) in changes {
        let mut new = plain();
        *new.pointer_mut(at).unwrap() = value;
        let why = judged(&plain(), &new, &[], &[]).unwrap_err();
        assert!(why.contains(words), "{at}: {why}");
    }
}

#[test]
fn what_a_person_changed_or_nobody_set_is_not_missed() {
    let mut old = plain();
    old["HostConfig"]["Memory"] = json!(64);
    assert!(judged(&old, &plain(), &[], &[]).is_err());
    assert_eq!(judged(&old, &plain(), &["memory"], &[]), Ok(()));
    // The score an engine writes where nobody set one.
    let mut new = plain();
    new["HostConfig"]["OomScoreAdj"] = json!(200);
    assert_eq!(judged(&plain(), &new, &[], &[]), Ok(()));
    // Options in another order are the same.
    let mut new = plain();
    new["HostConfig"]["Tmpfs"]["/run/x"] = json!("nosuid,rw");
    assert_eq!(judged(&plain(), &new, &[], &[]), Ok(()));
}

#[test]
fn a_card_given_by_name_is_looked_for_once_it_runs() {
    let mut old = plain();
    old["HostConfig"]["Devices"] = json!([
        {"PathInContainer": "/dev/nvidia0"},
        {"PathInContainer": "/dev/dri/card0"}
    ]);
    // Made and not yet run: only what was asked for by path.
    let mut made = plain();
    made["HostConfig"]["Devices"] = json!([{"PathInContainer": "/dev/dri/card0"}]);
    let device = |host: &str, container: &str| crate::unreported::Device {
        host: host.to_string(),
        container: container.to_string(),
        mode: String::new(),
    };
    let set = Unreported {
        devices: vec![
            device("nvidia.com/gpu=all", ""),
            device("/dev/dri", "/dev/dri"),
        ],
        ..Unreported::default()
    };
    assert_eq!(made_whole(&old, &made, &asked(), &[], &set), Ok(()));
    // By path it must be there before the start.
    let why = made_whole(&old, &plain(), &asked(), &[], &set).unwrap_err();
    assert!(why.contains("devices"), "{why}");
    // And the card's once it runs.
    assert!(devices_whole(&old, &made).is_err());
    assert_eq!(devices_whole(&old, &old), Ok(()));
}

#[test]
fn a_cpu_limit_is_its_rate() {
    let mut old = plain();
    old["HostConfig"]["NanoCpus"] = json!(500_000_000);
    old["HostConfig"]["CpuPeriod"] = json!(50_000);
    old["HostConfig"]["CpuQuota"] = json!(25_000);
    let mut new = old.clone();
    new["HostConfig"]["CpuPeriod"] = json!(100_000);
    new["HostConfig"]["CpuQuota"] = json!(50_000);
    assert_eq!(judged(&old, &new, &[], &[]), Ok(()));
    new["HostConfig"]["NanoCpus"] = json!(1_000_000_000);
    assert!(
        judged(&old, &new, &[], &[])
            .unwrap_err()
            .contains("CPU limit")
    );
}
