//! The machine's engine, read now (C5 Task 12).

use bollard::Docker;
use bollard::models::{SystemInfo, SystemVersion};
use ghostship_proto::engine_info::{EngineInfo, clean, rootless_from};

fn count(value: Option<i64>) -> u32 {
    u32::try_from(value.unwrap_or(0).max(0)).unwrap_or(u32::MAX)
}

/// The answer from the engine's own two.
pub fn from_parts(info: SystemInfo, version: SystemVersion) -> EngineInfo {
    let podman = version
        .components
        .as_deref()
        .unwrap_or_default()
        .iter()
        .any(|component| component.name.to_lowercase().contains("podman"));
    let security = info.security_options.unwrap_or_default();
    clean(&EngineInfo {
        engine: if podman { "Podman" } else { "Docker" }.to_string(),
        version: version.version.or(info.server_version).unwrap_or_default(),
        api_version: version.api_version.unwrap_or_default(),
        os: info.operating_system.unwrap_or_default(),
        kernel: info.kernel_version.unwrap_or_default(),
        arch: info.architecture.unwrap_or_default(),
        storage_driver: info.driver.unwrap_or_default(),
        logging_driver: info.logging_driver.unwrap_or_default(),
        cgroup_version: info
            .cgroup_version
            .map(|found| found.to_string())
            .unwrap_or_default(),
        cgroup_driver: info
            .cgroup_driver
            .map(|found| found.to_string())
            .unwrap_or_default(),
        rootless: rootless_from(&security),
        cpus: count(info.ncpu),
        memory: u64::try_from(info.mem_total.unwrap_or(0).max(0)).unwrap_or(0),
        root_dir: info.docker_root_dir.unwrap_or_default(),
        containers: count(info.containers),
        running: count(info.containers_running),
        paused: count(info.containers_paused),
        stopped: count(info.containers_stopped),
        images: count(info.images),
        security,
    })
}

pub async fn read(docker: &Docker) -> Result<EngineInfo, String> {
    let info = docker
        .info()
        .await
        .map_err(|error| format!("can't read the engine: {error}"))?;
    let version = docker
        .version()
        .await
        .map_err(|error| format!("can't read the engine's version: {error}"))?;
    let mut read = from_parts(info, version);
    without(&mut read, &crate::pods::infra_states());
    Ok(read)
}

/// Podman counts its pods' infra containers too; no list has them, so the
/// counts leave them out as well.
fn without(info: &mut EngineInfo, infra: &[String]) {
    for state in infra {
        let of_state = match state.as_str() {
            "running" => &mut info.running,
            "paused" => &mut info.paused,
            _ => &mut info.stopped,
        };
        *of_state = of_state.saturating_sub(1);
        info.containers = info.containers.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bollard::models::SystemVersionComponents;

    #[test]
    fn the_counts_leave_infra_containers_out() {
        let mut info = from_parts(
            SystemInfo {
                containers: Some(6),
                containers_running: Some(3),
                containers_paused: Some(0),
                containers_stopped: Some(3),
                ..SystemInfo::default()
            },
            SystemVersion::default(),
        );
        without(&mut info, &["running".to_owned(), "exited".to_owned()]);
        assert_eq!(
            (info.containers, info.running, info.paused, info.stopped),
            (4, 2, 0, 2)
        );
        // More of them than the engine counted, for a moment: never below 0.
        without(&mut info, &["paused".to_owned()]);
        assert_eq!((info.containers, info.paused), (3, 0));
    }

    #[test]
    fn engine_page_shows_rootless_podman() {
        let info = SystemInfo {
            security_options: Some(vec![
                "name=seccomp,profile=default".into(),
                "name=rootless".into(),
            ]),
            driver: Some("overlay".into()),
            containers: Some(3),
            containers_running: Some(2),
            ncpu: Some(8),
            ..SystemInfo::default()
        };
        let version = SystemVersion {
            components: Some(vec![SystemVersionComponents {
                name: "Podman Engine".into(),
                version: "5.4.0".into(),
                details: None,
            }]),
            version: Some("5.4.0".into()),
            api_version: Some("1.41".into()),
            ..SystemVersion::default()
        };
        let read = from_parts(info, version);
        assert_eq!(read.engine, "Podman");
        assert!(read.rootless);
        assert_eq!((read.containers, read.running, read.cpus), (3, 2, 8));
        assert_eq!(read.storage_driver, "overlay");
    }

    #[test]
    fn docker_says_docker() {
        let read = from_parts(SystemInfo::default(), SystemVersion::default());
        assert_eq!(read.engine, "Docker");
        assert!(!read.rootless);
    }
}
