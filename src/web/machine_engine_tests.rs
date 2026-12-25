use super::*;

#[test]
fn engine_page_shows_rootless_podman() {
    let info = EngineInfo {
        engine: "Podman".into(),
        version: "5.4.0".into(),
        rootless: true,
        cgroup_version: "2".into(),
        cgroup_driver: "systemd".into(),
        containers: 3,
        running: 2,
        stopped: 1,
        security: vec!["name=rootless".into()],
        ..EngineInfo::default()
    };
    let page = facts(&info).into_string();
    assert!(page.contains("Podman"));
    assert!(page.contains(words::ENGINE_ROOTLESS));
    assert!(page.contains("version 2, systemd"));
    assert!(page.contains("3: 2 running, 0 paused, 1 stopped"));
    // Empty facts are left out, not shown blank.
    assert!(!page.contains(words::ENGINE_KERNEL));
}

#[test]
fn an_old_ghostship_says_to_update() {
    let page = section(None, &DiskTotals::default()).into_string();
    assert!(page.contains(words::ENGINE_UPDATE));
    assert!(page.contains(words::ENGINE_DISK));
}
