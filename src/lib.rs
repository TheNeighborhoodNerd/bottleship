//! Bottleship (the website in a bottle).
//!
//! So far: a server that starts and keeps its data in one SQLite file
//! (roadmap step 1), login and access rules laid down as types (step 2, see
//! [`auth`]), accessible building blocks for screens (step 3, see [`web`]),
//! and accounts, sessions, guessing limits and two-factor with the screens to
//! use them (steps 4 and 5): first-run set-up, signing in, the admin home,
//! "where you are signed in", and two-factor set-up. Later steps added the
//! admin backend with groups and an activity log (step 6), hosted websites
//! (step 7), and who may open each website, with a menu of them and a
//! single access check for who may see what (step 8, see [`access`]).

/// The version of Bottleship this is, as `bottleship --version` and the admin home show it.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where the image keeps the commit it was built from (Dockerfile, `BUILD`).
/// A file, not an environment variable: tools that recreate a container copy
/// the old one's variables, which would go on naming the old build.
const BUILD_PATH: &str = "/usr/share/bottleship/build";

/// Where the image keeps its version label (Dockerfile, `VERSION`).
const LABEL_PATH: &str = "/usr/share/bottleship/version";

/// Whether this is a nightly: its image was labelled `<version>-nightly.…`.
/// Read from the image alone, never from anything a request says.
#[must_use]
pub fn nightly() -> bool {
    static NIGHTLY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *NIGHTLY.get_or_init(|| is_nightly(&std::fs::read_to_string(LABEL_PATH).unwrap_or_default()))
}

fn is_nightly(label: &str) -> bool {
    label
        .trim()
        .strip_prefix(VERSION)
        .is_some_and(|rest| rest.starts_with("-nightly."))
}

/// The version with the exact build, `0.0.5 (15f5e13b)`, as the settings show
/// it. A program built without that file (by hand, say) says so.
pub fn exact_version() -> &'static str {
    static EXACT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    EXACT.get_or_init(|| {
        with_build(
            std::fs::read_to_string(BUILD_PATH)
                .unwrap_or_default()
                .trim(),
        )
    })
}

fn with_build(commit: &str) -> String {
    let known =
        (7..=64).contains(&commit.len()) && commit.bytes().all(|byte| byte.is_ascii_hexdigit());
    if known {
        format!("{VERSION} ({})", &commit[..commit.len().min(8)])
    } else {
        format!("{VERSION} (build unknown)")
    }
}

pub mod access;
pub mod addresses;
pub mod alerts;
pub mod announcements;
pub mod api;
pub mod apps;
pub mod auth;
pub mod backup;
pub mod boards;
pub mod caddy;
pub mod capabilities;
pub mod chat_signin;
pub mod cloudflare;
pub mod codeplugins;
pub mod collections;
pub mod config;
pub mod connections;
pub mod contact;
pub mod content;
pub mod dashboards;
pub mod db;
pub mod events;
pub mod features;
pub mod fetch;
pub mod gitpublish;
pub mod history;
pub mod home;
pub mod homepage;
pub mod hub_site;
pub mod icons;
pub mod imports;
pub mod integrations;
pub mod jellyfin;
pub mod library;
pub mod log_help;
pub mod machines;
pub mod mail;
pub mod maintenance;
pub mod mastodon;
pub mod net;
pub mod network;
pub mod notifications;
pub mod oidc;
pub mod onboarding;
pub mod order;
pub mod outline;
pub mod overview;
pub mod own_metrics;
pub mod plex;
pub mod plugins;
pub mod privacy;
pub mod redirects;
pub mod reports;
pub mod search;
pub mod security;
pub mod sidebar;
pub mod sites;
pub mod stacks;
pub mod start_page;
pub mod streams;
pub mod theme;
pub mod tokens;
pub mod traefik;
pub mod updates;
pub mod upload_db;
pub mod uptime;
pub mod visits;
pub mod web;
pub mod welcome;
pub mod welcome_presets;
pub mod welcome_rules;
pub mod whats_new;
pub mod widgets;

#[cfg(test)]
mod tests {
    use super::{VERSION, is_nightly, with_build};

    #[test]
    fn only_a_nightlys_label_of_this_version_is_a_nightly() {
        assert!(is_nightly(&format!(
            "{VERSION}-nightly.202612260116.g241b54e9\n"
        )));
        for other in ["", "dev", VERSION, "0.0.0-nightly.202612260116.g241b54e9"] {
            assert!(!is_nightly(other), "{other}");
        }
    }

    #[test]
    fn the_exact_version_names_the_commit_or_says_it_is_unknown() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(with_build(commit), format!("{VERSION} (01234567)"));
        assert_eq!(with_build("0123456"), format!("{VERSION} (0123456)"));
        for not in ["", "dev", "012345", "<b>12345678</b>", "é1234567"] {
            assert_eq!(with_build(not), format!("{VERSION} (build unknown)"));
        }
    }
}
