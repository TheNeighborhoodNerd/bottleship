//! The engine crate is a library Ghostship imports: it must not reach the
//! link to Bottleship, nor read Ghostship's own settings (Ghostship checks
//! allow words and the protected set before calling in).

const MANIFEST: &str = include_str!("../Cargo.toml");
const SOURCES: [(&str, &str); 10] = [
    ("containers.rs", include_str!("../src/containers.rs")),
    ("files.rs", include_str!("../src/files.rs")),
    ("inspect.rs", include_str!("../src/inspect.rs")),
    ("libpod.rs", include_str!("../src/libpod.rs")),
    ("logs.rs", include_str!("../src/logs.rs")),
    ("pods.rs", include_str!("../src/pods.rs")),
    ("storage.rs", include_str!("../src/storage.rs")),
    ("systemd.rs", include_str!("../src/systemd.rs")),
    ("update.rs", include_str!("../src/update.rs")),
    ("usage.rs", include_str!("../src/usage.rs")),
];

#[test]
fn engine_has_no_link_or_settings() {
    for package in ["tokio-tungstenite", "ghostship =", "rustls", "tokio-rustls"] {
        assert!(
            !MANIFEST.contains(package),
            "the engine crate must not depend on {package}"
        );
    }
    for (file, whole) in SOURCES {
        // Production code only: a test may name its own test-only variables.
        let source = whole.split("#[cfg(test)]").next().unwrap_or(whole);
        assert!(
            !source.contains("env::var(\"GHOSTSHIP_"),
            "{file} reads a Ghostship setting itself"
        );
        assert!(
            !source.contains("crate::config") && !source.contains("crate::link"),
            "{file} reaches into Ghostship"
        );
    }
}
