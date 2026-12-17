//! The machine's engine (C5 Task 12, Portainer's "Host"): which engine and
//! version, how it runs (rootless, cgroups, storage driver) and counts.
//! Read only; needs `containers`. Disk use comes from the storage answer.

use serde::{Deserialize, Serialize};

pub const FEATURE_ENGINE_INFO: &str = "engine_info";
/// The allow word it needs.
pub const WORD: &str = "containers";
/// Longest text kept for one field, and most security options.
const MAX_TEXT: usize = 200;
const MAX_OPTIONS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineInfoRequest {
    pub id: u64,
    pub at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineInfo {
    /// "Docker" or "Podman".
    pub engine: String,
    pub version: String,
    pub api_version: String,
    pub os: String,
    pub kernel: String,
    pub arch: String,
    pub storage_driver: String,
    pub logging_driver: String,
    pub cgroup_version: String,
    pub cgroup_driver: String,
    pub rootless: bool,
    pub cpus: u32,
    pub memory: u64,
    pub root_dir: String,
    pub containers: u32,
    pub running: u32,
    pub paused: u32,
    pub stopped: u32,
    pub images: u32,
    /// The engine's security options, like `name=seccomp,profile=default`.
    pub security: Vec<String>,
}

fn short(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect()
}

/// Whether the engine's security options say it runs rootless.
pub fn rootless_from(security: &[String]) -> bool {
    security
        .iter()
        .any(|option| option.split(',').any(|part| part == "name=rootless"))
}

/// Cut to size and free of control characters, at both ends.
pub fn clean(info: &EngineInfo) -> EngineInfo {
    let security: Vec<String> = info
        .security
        .iter()
        .take(MAX_OPTIONS)
        .map(|option| short(option))
        .collect();
    EngineInfo {
        engine: short(&info.engine),
        version: short(&info.version),
        api_version: short(&info.api_version),
        os: short(&info.os),
        kernel: short(&info.kernel),
        arch: short(&info.arch),
        storage_driver: short(&info.storage_driver),
        logging_driver: short(&info.logging_driver),
        cgroup_version: short(&info.cgroup_version),
        cgroup_driver: short(&info.cgroup_driver),
        rootless: info.rootless || rootless_from(&security),
        security,
        root_dir: short(&info.root_dir),
        ..info.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rootless_is_read_from_the_security_options() {
        let options = vec![
            "name=seccomp,profile=default".to_string(),
            "name=rootless".to_string(),
        ];
        assert!(rootless_from(&options));
        assert!(!rootless_from(
            &["name=seccomp,profile=default".to_string()]
        ));
        let info = EngineInfo {
            security: options,
            ..EngineInfo::default()
        };
        assert!(clean(&info).rootless);
    }

    #[test]
    fn long_and_odd_text_is_cut() {
        let info = EngineInfo {
            kernel: format!("6.12\u{1b}[31m{}", "x".repeat(500)),
            security: vec!["a".to_string(); 40],
            ..EngineInfo::default()
        };
        let cleaned = clean(&info);
        assert_eq!(cleaned.kernel.chars().count(), MAX_TEXT);
        assert!(!cleaned.kernel.contains('\u{1b}'));
        assert_eq!(cleaned.security.len(), MAX_OPTIONS);
    }
}
