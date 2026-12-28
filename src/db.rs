//! The database: one SQLite file in the data folder (f04).
//!
//! SQLite does its work on the calling thread, so every database call is run
//! on a helper thread through [`Db::call`]. That keeps the web server free to
//! answer other requests in the meantime.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rusqlite::{Connection, TransactionBehavior};

use crate::config::Config;

/// Changes to the database layout, oldest first. Each one runs exactly once
/// per database. Never edit or reorder an entry that has been released: add a
/// new one instead.
const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "settings",
        sql: include_str!("../migrations/0001_settings.sql"),
    },
    Migration {
        version: 2,
        name: "accounts",
        sql: include_str!("../migrations/0002_accounts.sql"),
    },
    Migration {
        version: 3,
        name: "groups_and_activity",
        sql: include_str!("../migrations/0003_groups_and_activity.sql"),
    },
    Migration {
        version: 4,
        name: "sites",
        sql: include_str!("../migrations/0004_sites.sql"),
    },
    Migration {
        version: 5,
        name: "site_access",
        sql: include_str!("../migrations/0005_site_access.sql"),
    },
    Migration {
        version: 6,
        name: "ranks",
        sql: include_str!("../migrations/0006_ranks.sql"),
    },
    Migration {
        version: 7,
        name: "dashboards",
        sql: include_str!("../migrations/0007_dashboards.sql"),
    },
    Migration {
        version: 8,
        name: "pages",
        sql: include_str!("../migrations/0008_pages.sql"),
    },
    Migration {
        version: 9,
        name: "apps",
        sql: include_str!("../migrations/0009_apps.sql"),
    },
    Migration {
        version: 10,
        name: "apps_api_key",
        sql: include_str!("../migrations/0010_apps_api_key.sql"),
    },
    Migration {
        version: 11,
        name: "no_homepage",
        sql: include_str!("../migrations/0011_no_homepage.sql"),
    },
    Migration {
        version: 12,
        name: "app_widgets",
        sql: include_str!("../migrations/0012_app_widgets.sql"),
    },
    Migration {
        version: 13,
        name: "app_passes",
        sql: include_str!("../migrations/0013_app_passes.sql"),
    },
    Migration {
        version: 14,
        name: "tickets_bound_to_a_browser",
        sql: include_str!("../migrations/0014_tickets_bound_to_a_browser.sql"),
    },
    Migration {
        version: 15,
        name: "site_files_on_disk",
        sql: include_str!("../migrations/0015_site_files_on_disk.sql"),
    },
    Migration {
        version: 16,
        name: "used_tickets_remembered",
        sql: include_str!("../migrations/0016_used_tickets_remembered.sql"),
    },
    Migration {
        version: 17,
        name: "backups",
        sql: include_str!("../migrations/0017_backups.sql"),
    },
    Migration {
        version: 18,
        name: "invites",
        sql: include_str!("../migrations/0018_invites.sql"),
    },
    Migration {
        version: 19,
        name: "email",
        sql: include_str!("../migrations/0019_email.sql"),
    },
    Migration {
        version: 20,
        name: "email_review",
        sql: include_str!("../migrations/0020_email_review.sql"),
    },
    // Step 17 was built as migration 20 alongside the step 16 review fixes;
    // it became 21 when both were merged (2026-11-15).
    Migration {
        version: 21,
        name: "jellyfin",
        sql: include_str!("../migrations/0021_jellyfin.sql"),
    },
    Migration {
        version: 22,
        name: "plex",
        sql: include_str!("../migrations/0022_plex.sql"),
    },
    Migration {
        version: 23,
        name: "other_logins",
        sql: include_str!("../migrations/0023_other_logins.sql"),
    },
    Migration {
        version: 24,
        name: "confirmed_sessions",
        sql: include_str!("../migrations/0024_confirmed_sessions.sql"),
    },
    // Step 20 was built as 22 alongside steps 18 and 19, became 24 when
    // merged after them, and 25 when merged after issue #14 (2026-11-16).
    Migration {
        version: 25,
        name: "invite_uses",
        sql: include_str!("../migrations/0025_invite_uses.sql"),
    },
    Migration {
        version: 26,
        name: "site_polish",
        sql: include_str!("../migrations/0026_site_polish.sql"),
    },
    // Step 22 was built as 26 beside step 21's branch, which also used 26;
    // it became 27 when merged after it.
    Migration {
        version: 27,
        name: "running_the_site",
        sql: include_str!("../migrations/0027_running_the_site.sql"),
    },
    // Step 24's layout work (s47).
    Migration {
        version: 28,
        name: "sidebar_and_branding",
        sql: include_str!("../migrations/0028_sidebar_and_branding.sql"),
    },
    // Home (the homepage plan, 2026-11-17).
    Migration {
        version: 29,
        name: "homepage",
        sql: include_str!("../migrations/0029_homepage.sql"),
    },
    // The theme system (step 25, s32). Built as 0028; renumbered after the
    // layout and homepage took 28 and 29.
    Migration {
        version: 30,
        name: "theme_system",
        sql: include_str!("../migrations/0030_theme_system.sql"),
    },
    // Home's choices forget a deleted page, dashboard, subdomain or app.
    Migration {
        version: 31,
        name: "home_choices_follow_deletes",
        sql: include_str!("../migrations/0031_home_choices_follow_deletes.sql"),
    },
    // Plugins, tier 1 (step 27): theme packages become plugins.
    Migration {
        version: 32,
        name: "plugins",
        sql: include_str!("../migrations/0032_plugins.sql"),
    },
    // Collections (step 27b), and plugin collection shapes.
    Migration {
        version: 33,
        name: "collections",
        sql: include_str!("../migrations/0033_collections.sql"),
    },
    // Edge security (step 28): requests that tried to get around Caddy.
    Migration {
        version: 34,
        name: "edge",
        sql: include_str!("../migrations/0034_edge.sql"),
    },
    // Capabilities and app connections (step 29).
    Migration {
        version: 35,
        name: "capabilities_and_connections",
        sql: include_str!("../migrations/0035_capabilities_and_connections.sql"),
    },
    // Starter integrations (step 31).
    Migration {
        version: 36,
        name: "starter_integrations",
        sql: include_str!("../migrations/0036_starter_integrations.sql"),
    },
    // Contact forms (step 33).
    Migration {
        version: 37,
        name: "contact_messages",
        sql: include_str!("../migrations/0037_contact_messages.sql"),
    },
    // Admin tokens and publishing from Git (step 34).
    Migration {
        version: 38,
        name: "tokens_and_git",
        sql: include_str!("../migrations/0038_tokens_and_git.sql"),
    },
    // Bottleship's API (step 35).
    Migration {
        version: 39,
        name: "api",
        sql: include_str!("../migrations/0039_api.sql"),
    },
    // Onboarding and app access (step 37).
    Migration {
        version: 40,
        name: "onboarding",
        sql: include_str!("../migrations/0040_onboarding.sql"),
    },
    // Alerts and push notifications (step 38).
    Migration {
        version: 41,
        name: "alerts",
        sql: include_str!("../migrations/0041_alerts.sql"),
    },
    // Uptime and status page (step 40).
    Migration {
        version: 42,
        name: "uptime",
        sql: include_str!("../migrations/0042_uptime.sql"),
    },
    // The Admin is told when a Co-Admin acts on their things (2026-11-18).
    Migration {
        version: 43,
        name: "co_admin_action",
        sql: include_str!("../migrations/0043_co_admin_action.sql"),
    },
    // Code plugins (step 36).
    Migration {
        version: 44,
        name: "code_plugins",
        sql: include_str!("../migrations/0044_code_plugins.sql"),
    },
    // Code plugins' collection grants go with the collection (step 36 review).
    Migration {
        version: 45,
        name: "code_plugin_grants",
        sql: include_str!("../migrations/0045_code_plugin_grants.sql"),
    },
    // Ghostship's machines and their stats (step 44a).
    Migration {
        version: 46,
        name: "machines",
        sql: include_str!("../migrations/0046_machines.sql"),
    },
    // Step 44b: when a machine's allow list may be changed.
    Migration {
        version: 47,
        name: "machine_unlock",
        sql: include_str!("../migrations/0047_machine_unlock.sql"),
    },
    // Step 44d: an update that was put back raises an alert.
    Migration {
        version: 48,
        name: "update_put_back",
        sql: include_str!("../migrations/0048_update_put_back.sql"),
    },
    // Step 44e: what is wrong on each machine, and its alerts.
    Migration {
        version: 49,
        name: "machine_conditions",
        sql: include_str!("../migrations/0049_machine_conditions.sql"),
    },
    // Step 39: passkeys and their ceremonies.
    Migration {
        version: 50,
        name: "passkeys",
        sql: include_str!("../migrations/0050_passkeys.sql"),
    },
    // Step 44f: the machine that watches Bottleship.
    Migration {
        version: 51,
        name: "machine_watcher",
        sql: include_str!("../migrations/0051_machine_watcher.sql"),
    },
    // App tile icons.
    Migration {
        version: 52,
        name: "tile_icons",
        sql: include_str!("../migrations/0052_tile_icons.sql"),
    },
    // Step 43: Cloudflare tunnel or dynamic DNS.
    Migration {
        version: 53,
        name: "cloudflare",
        sql: include_str!("../migrations/0053_cloudflare.sql"),
    },
    // Step 44b: the devices on the home network.
    Migration {
        version: 54,
        name: "network",
        sql: include_str!("../migrations/0054_network.sql"),
    },
    // Step 44c: Ghostship machines as sources of devices.
    Migration {
        version: 55,
        name: "network_sources",
        sql: include_str!("../migrations/0055_network_sources.sql"),
    },
    // Step 44d: each admin's map layout.
    Migration {
        version: 56,
        name: "network_layouts",
        sql: include_str!("../migrations/0056_network_layouts.sql"),
    },
    // Step 45d: accounts in more apps.
    Migration {
        version: 57,
        name: "app_account_names",
        sql: include_str!("../migrations/0057_app_account_names.sql"),
    },
    // Step 45e: the server-health tile, and who added each machine.
    Migration {
        version: 58,
        name: "machine_tiles",
        sql: include_str!("../migrations/0058_machine_tiles.sql"),
    },
    // Step 49b: history of widgets' numbers.
    Migration {
        version: 59,
        name: "number_history",
        sql: include_str!("../migrations/0059_number_history.sql"),
    },
    // Step 49c: alert rules on widgets' numbers, and two event kinds.
    Migration {
        version: 60,
        name: "number_rules",
        sql: include_str!("../migrations/0060_number_rules.sql"),
    },
    // Step 49e: heartbeats, for jobs Bottleship can't watch.
    Migration {
        version: 61,
        name: "heartbeats",
        sql: include_str!("../migrations/0061_heartbeats.sql"),
    },
    // Step 49e: TCP and DNS checks an admin adds.
    Migration {
        version: 62,
        name: "port_checks",
        sql: include_str!("../migrations/0062_port_checks.sql"),
    },
    // Step 49f: scrape tokens for Bottleship's own /metrics.
    Migration {
        version: 63,
        name: "scrape_tokens",
        sql: include_str!("../migrations/0063_scrape_tokens.sql"),
    },
    // Step 52: who made each device, as a source names it.
    Migration {
        version: 64,
        name: "device_makers",
        sql: include_str!("../migrations/0064_device_makers.sql"),
    },
    // Issue #60: uptime checks on an app's own health page.
    Migration {
        version: 65,
        name: "monitor_health_pages",
        sql: include_str!("../migrations/0065_monitor_health_pages.sql"),
    },
    // Step 51: what each machine runs, for the container map.
    Migration {
        version: 66,
        name: "machine_inventory",
        sql: include_str!("../migrations/0066_machine_inventory.sql"),
    },
    // Step 51c: host watch's conditions, known things and baselines.
    Migration {
        version: 67,
        name: "host_watch",
        sql: include_str!("../migrations/0067_host_watch.sql"),
    },
    // Step 50a: Suricata's alerts and health, from Ghostship.
    Migration {
        version: 68,
        name: "security_alerts",
        sql: include_str!("../migrations/0068_security_alerts.sql"),
    },
    // Step 50b: the Security page's settings, mutes and counts.
    Migration {
        version: 69,
        name: "security_page",
        sql: include_str!("../migrations/0069_security_page.sql"),
    },
    // Step 52: which devices answered the service check on which ports.
    Migration {
        version: 70,
        name: "network_ports",
        sql: include_str!("../migrations/0070_network_ports.sql"),
    },
    // Step 52: where a machine's name for a device came from.
    Migration {
        version: 71,
        name: "device_name_sources",
        sql: include_str!("../migrations/0071_device_name_sources.sql"),
    },
    // Step 45 (f132): a to-do state for app accounts an admin locks by hand.
    Migration {
        version: 72,
        name: "lock_by_hand",
        sql: include_str!("../migrations/0072_lock_by_hand.sql"),
    },
    // The admin UI rework: a look is applied at once, row 2 is for Undo.
    Migration {
        version: 73,
        name: "look_undo",
        sql: include_str!("../migrations/0073_look_undo.sql"),
    },
    // The fun themes' colour sets (step 26): the site's and each person's.
    Migration {
        version: 74,
        name: "colour_sets",
        sql: include_str!("../migrations/0074_colour_sets.sql"),
    },
    // Alerts when a known device changes its name or maker, opens a new port,
    // or is gone for the days the admin chose (step 52, f153).
    Migration {
        version: 75,
        name: "device_change_alerts",
        sql: include_str!("../migrations/0075_device_change_alerts.sql"),
    },
    // Graphics cards in a machine's readings (step 49d).
    Migration {
        version: 76,
        name: "gpu_readings",
        sql: include_str!("../migrations/0076_gpu_readings.sql"),
    },
    // System services on bare metal (step 49d-2).
    Migration {
        version: 77,
        name: "system_services",
        sql: include_str!("../migrations/0077_system_services.sql"),
    },
    // More than one site in one Bottleship (step 48b): the main site is
    // number 1 and every site-level table learns which site a row is on.
    Migration {
        version: 78,
        name: "hub_sites",
        sql: include_str!("../migrations/0078_hub_sites.sql"),
    },
    // Which site groups each admin left open in the settings menu (step 48a).
    Migration {
        version: 79,
        name: "hub_site_folds",
        sql: include_str!("../migrations/0079_hub_site_folds.sql"),
    },
    // Signing in on another site's domain through the main one (step 48d).
    Migration {
        version: 80,
        name: "hub_site_passes",
        sql: include_str!("../migrations/0080_hub_site_passes.sql"),
    },
    // Drive health from SMART (step 49d-3).
    Migration {
        version: 81,
        name: "drive_health",
        sql: include_str!("../migrations/0081_drive_health.sql"),
    },
    // Cloudflare zones beyond the main one (step 48e).
    Migration {
        version: 82,
        name: "cloudflare_zones",
        sql: include_str!("../migrations/0082_cloudflare_zones.sql"),
    },
    Migration {
        version: 83,
        name: "machine_addresses",
        sql: include_str!("../migrations/0083_machine_addresses.sql"),
    },
    Migration {
        version: 84,
        name: "post_to_app",
        sql: include_str!("../migrations/0084_post_to_app.sql"),
    },
    // An app's API key in the web address only when turned on (#197).
    Migration {
        version: 85,
        name: "apps_key_in_address",
        sql: include_str!("../migrations/0085_apps_key_in_address.sql"),
    },
    // Homarr-style boards (#116): dashboards become Homarr-style boards. Its tiles' places
    // are made in Rust right after (see `rust_step`).
    Migration {
        version: 86,
        name: "boards",
        sql: include_str!("../migrations/0086_boards.sql"),
    },
    // Plugins may bring log explanations (#31, step B).
    Migration {
        version: 87,
        name: "plugin_log_help",
        sql: include_str!("../migrations/0087_plugin_log_help.sql"),
    },
    // What board items read through app connections (#116, 64e).
    Migration {
        version: 88,
        name: "connection_reads",
        sql: include_str!("../migrations/0088_connection_reads.sql"),
    },
    // Search engines (#116, 64g).
    Migration {
        version: 89,
        name: "search_engines",
        sql: include_str!("../migrations/0089_search_engines.sql"),
    },
    // Boards' background pictures (#116, 64d).
    Migration {
        version: 90,
        name: "board_pictures",
        sql: include_str!("../migrations/0090_board_pictures.sql"),
    },
    // What board items ask app connections for (#116, 64f).
    Migration {
        version: 91,
        name: "connection_views",
        sql: include_str!("../migrations/0091_connection_views.sql"),
    },
    Migration {
        version: 92,
        name: "home_boards",
        sql: include_str!("../migrations/0092_home_boards.sql"),
    },
    // No Google or YouTube search (2026-11-25).
    Migration {
        version: 93,
        name: "no_google_search",
        sql: include_str!("../migrations/0093_no_google_search.sql"),
    },
    // Network in each person's own menu, or not (2026-11-25).
    Migration {
        version: 94,
        name: "menu_network",
        sql: include_str!("../migrations/0094_menu_network.sql"),
    },
    // Optional features, off by default (#301); 0095 in the combine with #311's 0094.
    Migration {
        version: 95,
        name: "optional_features",
        sql: include_str!("../migrations/0095_optional_features.sql"),
    },
    // Time-limited access: invite lengths, ends, locks (#315).
    Migration {
        version: 96,
        name: "time_limited_access",
        sql: include_str!("../migrations/0096_time_limited_access.sql"),
    },
    // Each person's own menu, in every theme (#324).
    Migration {
        version: 97,
        name: "account_menu",
        sql: include_str!("../migrations/0097_account_menu.sql"),
    },
    // Each monitor's own timing and rules (Uptime Kuma parity, U2), after
    // #315's 0096 and the account menu's 0097 (#324).
    Migration {
        version: 98,
        name: "monitor_timing",
        sql: include_str!("../migrations/0098_monitor_timing.sql"),
    },
    // Alerts like Uptime Kuma's: resend while down, which places hear a
    // monitor, the "still down" event (U3, #336).
    Migration {
        version: 99,
        name: "monitor_alerts",
        sql: include_str!("../migrations/0099_monitor_alerts.sql"),
    },
    // Containers and Security join the menu's items (#323).
    Migration {
        version: 100,
        name: "menu_containers_security",
        sql: include_str!("../migrations/0100_menu_containers_security.sql"),
    },
    // Each person's own notifications (#323).
    Migration {
        version: 101,
        name: "notifications",
        sql: include_str!("../migrations/0101_notifications.sql"),
    },
    // The members' machines view is gone (2026-11-28), and its switch.
    Migration {
        version: 102,
        name: "members_machines_off",
        sql: include_str!("../migrations/0102_members_machines_off.sql"),
    },
    // Default's icons on many colours or one (2026-11-29).
    Migration {
        version: 103,
        name: "look_icon_colours",
        sql: include_str!("../migrations/0103_look_icon_colours.sql"),
    },
    // What each source says a device is doing now (Network plan, part 2).
    Migration {
        version: 104,
        name: "network_now",
        sql: include_str!("../migrations/0104_network_now.sql"),
    },
    // OpenDyslexic among the look's fonts (2026-11-29).
    Migration {
        version: 105,
        name: "dyslexic_font",
        sql: include_str!("../migrations/0105_dyslexic_font.sql"),
    },
    // App tiles' copies of their app's name and address, made the same (#380).
    Migration {
        version: 106,
        name: "app_tile_copies",
        sql: include_str!("../migrations/0106_app_tile_copies.sql"),
    },
    // Saved lines naming who watches, from before admins-only words (#396).
    Migration {
        version: 107,
        name: "forget_watchers",
        sql: include_str!("../migrations/0107_forget_watchers.sql"),
    },
    // Swap, network speed and disk speed in each reading.
    Migration {
        version: 108,
        name: "more_readings",
        sql: include_str!("../migrations/0108_more_readings.sql"),
    },
    // A new kind of machine condition: busy (processor or memory held high).
    Migration {
        version: 109,
        name: "busy_conditions",
        sql: include_str!("../migrations/0109_busy_conditions.sql"),
    },
    // Alert limits an owner sets for one machine.
    Migration {
        version: 110,
        name: "machine_limits",
        sql: include_str!("../migrations/0110_machine_limits.sql"),
    },
    // The machine's cores at each reading, for load as a share of them.
    Migration {
        version: 111,
        name: "machine_cores",
        sql: include_str!("../migrations/0111_machine_cores.sql"),
    },
    Migration {
        version: 112,
        name: "battery_conditions",
        sql: include_str!("../migrations/0112_battery_conditions.sql"),
    },
    Migration {
        version: 113,
        name: "limit_minutes",
        sql: include_str!("../migrations/0113_limit_minutes.sql"),
    },
    Migration {
        version: 114,
        name: "pools",
        sql: include_str!("../migrations/0114_pools.sql"),
    },
    Migration {
        version: 115,
        name: "checks",
        sql: include_str!("../migrations/0115_checks.sql"),
    },
    Migration {
        version: 116,
        name: "updates",
        sql: include_str!("../migrations/0116_updates.sql"),
    },
    Migration {
        version: 117,
        name: "look_board",
        sql: include_str!("../migrations/0117_look_board.sql"),
    },
    Migration {
        version: 118,
        name: "visit_details",
        sql: include_str!("../migrations/0118_visit_details.sql"),
    },
    Migration {
        version: 119,
        name: "html_pages",
        sql: include_str!("../migrations/0119_html_pages.sql"),
    },
    Migration {
        version: 120,
        name: "home_backdrops",
        sql: include_str!("../migrations/0120_home_backdrops.sql"),
    },
    Migration {
        version: 121,
        name: "plain_theme",
        sql: include_str!("../migrations/0121_plain_theme.sql"),
    },
    Migration {
        version: 122,
        name: "reports",
        sql: include_str!("../migrations/0122_reports.sql"),
    },
    // Home-screen icons without sign-in, per app (#499).
    Migration {
        version: 123,
        name: "home_screen_icons",
        sql: include_str!("../migrations/0123_home_screen_icons.sql"),
    },
    // A made-up half-finished sign-in can be stored (#498).
    Migration {
        version: 124,
        name: "decoy_pending_logins",
        sql: include_str!("../migrations/0124_decoy_pending_logins.sql"),
    },
    // Ping checks: the port becomes optional (a ping has none).
    Migration {
        version: 125,
        name: "ping_checks",
        sql: include_str!("../migrations/0125_ping_checks.sql"),
    },
    // What's new after an update (#491): what each person has seen.
    Migration {
        version: 126,
        name: "whats_new",
        sql: include_str!("../migrations/0126_whats_new.sql"),
    },
    // High-risk changes ask for a code or passkey every time (#514).
    Migration {
        version: 127,
        name: "passkey_proof",
        sql: include_str!("../migrations/0127_passkey_proof.sql"),
    },
    // Sites already in the owner's Caddy (#515).
    Migration {
        version: 128,
        name: "found_in_caddy",
        sql: include_str!("../migrations/0128_found_in_caddy.sql"),
    },
    // Earlier Caddyfiles, for undo (#515).
    Migration {
        version: 129,
        name: "caddyfile_backups",
        sql: include_str!("../migrations/0129_caddyfile_backups.sql"),
    },
    // Web page checks (#521).
    Migration {
        version: 130,
        name: "web_checks",
        sql: include_str!("../migrations/0130_web_checks.sql"),
    },
    // Groups and tags for status checks (#521).
    Migration {
        version: 131,
        name: "check_groups",
        sql: include_str!("../migrations/0131_check_groups.sql"),
    },
    // Maintenance times for status checks (#521).
    Migration {
        version: 132,
        name: "maintenance",
        sql: include_str!("../migrations/0132_maintenance.sql"),
    },
    // Why containers can't be read (#520).
    Migration {
        version: 133,
        name: "containers_problem",
        sql: include_str!("../migrations/0133_containers_problem.sql"),
    },
    // What each container used, by the hour and by the day (#519).
    Migration {
        version: 134,
        name: "container_usage_history",
        sql: include_str!("../migrations/0134_container_usage_history.sql"),
    },
    // Posting announcements on Mastodon too (#525).
    Migration {
        version: 135,
        name: "mastodon_poster",
        sql: include_str!("../migrations/0135_mastodon_poster.sql"),
    },
    // My diagram on the Network page.
    Migration {
        version: 136,
        name: "network_diagram",
        sql: include_str!("../migrations/0136_network_diagram.sql"),
    },
    Migration {
        version: 137,
        name: "found_apps_hidden",
        sql: include_str!("../migrations/0137_found_apps_hidden.sql"),
    },
    // Matrix rooms as alert places (#526).
    Migration {
        version: 138,
        name: "matrix_alerts",
        sql: include_str!("../migrations/0138_matrix_alerts.sql"),
    },
    Migration {
        version: 139,
        name: "reports_redesign",
        sql: include_str!("../migrations/0139_reports_redesign.sql"),
    },
    Migration {
        version: 140,
        name: "table_choices",
        sql: include_str!("../migrations/0140_table_choices.sql"),
    },
    Migration {
        version: 141,
        name: "welcome_steps",
        sql: include_str!("../migrations/0141_welcome_steps.sql"),
    },
    Migration {
        version: 142,
        name: "machine_reach",
        sql: include_str!("../migrations/0142_machine_reach.sql"),
    },
    Migration {
        version: 143,
        name: "board_app_home_address",
        sql: include_str!("../migrations/0143_board_app_home_address.sql"),
    },
    Migration {
        version: 144,
        name: "network_racks",
        sql: include_str!("../migrations/0144_network_racks.sql"),
    },
    Migration {
        version: 145,
        name: "visit_funnels",
        sql: include_str!("../migrations/0145_visit_funnels.sql"),
    },
    Migration {
        version: 146,
        name: "collection_notices",
        sql: include_str!("../migrations/0146_collection_notices.sql"),
    },
    Migration {
        version: 147,
        name: "privacy_acks",
        sql: include_str!("../migrations/0147_privacy_acks.sql"),
    },
    Migration {
        version: 148,
        name: "report_outbox",
        sql: include_str!("../migrations/0148_report_outbox.sql"),
    },
    Migration {
        version: 149,
        name: "report_forge",
        sql: include_str!("../migrations/0149_report_forge.sql"),
    },
    Migration {
        version: 150,
        name: "report_images",
        sql: include_str!("../migrations/0150_report_images.sql"),
    },
    Migration {
        version: 151,
        name: "custom_integrations",
        sql: include_str!("../migrations/0151_custom_integrations.sql"),
    },
    Migration {
        version: 152,
        name: "pages_in_top",
        sql: include_str!("../migrations/0152_pages_in_top.sql"),
    },
    // Network history: days to keep, events and link readings (Network plan).
    Migration {
        version: 153,
        name: "network_history",
        sql: include_str!("../migrations/0153_network_history.sql"),
    },
    // Before joining: an about text and rules to agree to (Task 19).
    Migration {
        version: 154,
        name: "join_rules",
        sql: include_str!("../migrations/0154_join_rules.sql"),
    },
    // Welcome steps for the members given one app (Task 20).
    Migration {
        version: 155,
        name: "welcome_step_app",
        sql: include_str!("../migrations/0155_welcome_step_app.sql"),
    },
    // A start page per group or person (Task 21).
    Migration {
        version: 156,
        name: "start_pages",
        sql: include_str!("../migrations/0156_start_pages.sql"),
    },
    // Diagram devices get a type, and links a label (Network plan).
    Migration {
        version: 157,
        name: "diagram_types_and_labels",
        sql: include_str!("../migrations/0157_diagram_types_and_labels.sql"),
    },
    // Visit counts get a switch, off for a new install (privacy decision 1).
    Migration {
        version: 158,
        name: "visits_switch",
        sql: include_str!("../migrations/0158_visits_switch.sql"),
    },
    // A member's Yes or No thanks (privacy decisions 3 and 6).
    Migration {
        version: 159,
        name: "privacy_choices",
        sql: include_str!("../migrations/0159_privacy_choices.sql"),
    },
    // Members' sign-in places: 30 days in full, 365 days the country.
    Migration {
        version: 160,
        name: "member_places",
        sql: include_str!("../migrations/0160_member_places.sql"),
    },
    // "Members don't use this" marks on the privacy notice.
    Migration {
        version: 161,
        name: "privacy_app_marks",
        sql: include_str!("../migrations/0161_privacy_app_marks.sql"),
    },
    // Unique visitors: one estimate a day, nothing about anyone.
    Migration {
        version: 162,
        name: "visits_unique",
        sql: include_str!("../migrations/0162_visits_unique.sql"),
    },
    Migration {
        version: 163,
        name: "device_announced",
        sql: include_str!("../migrations/0163_device_announced.sql"),
    },
    Migration {
        version: 164,
        name: "ssh_greeting",
        sql: include_str!("../migrations/0164_ssh_greeting.sql"),
    },
    // The feature words each machine's Ghostship says it has.
    Migration {
        version: 165,
        name: "machine_features",
        sql: include_str!("../migrations/0165_machine_features.sql"),
    },
    // Admins who put the "Pair a host" card away.
    Migration {
        version: 166,
        name: "ghostship_card",
        sql: include_str!("../migrations/0166_ghostship_card.sql"),
    },
    // Room for the 64-word allow list (the 300-character column would cut it).
    Migration {
        version: 167,
        name: "allow_words_room",
        sql: include_str!("../migrations/0167_allow_words_room.sql"),
    },
    Migration {
        version: 168,
        name: "machine_lldp",
        sql: include_str!("../migrations/0168_machine_lldp.sql"),
    },
    // Container alert rules (C6, from the Dozzle study).
    Migration {
        version: 169,
        name: "container_alert_rules",
        sql: include_str!("../migrations/0169_container_alert_rules.sql"),
    },
    // Slack and plain JSON webhooks as places for alerts.
    Migration {
        version: 170,
        name: "slack_webhook_alerts",
        sql: include_str!("../migrations/0170_slack_webhook_alerts.sql"),
    },
    // Which app ports answered as their app (Scanopy port, P3b).
    Migration {
        version: 171,
        name: "port_identified",
        sql: include_str!("../migrations/0171_port_identified.sql"),
    },
    // Containers C2: the newest update report from each machine.
    Migration {
        version: 172,
        name: "container_updates",
        sql: include_str!("../migrations/0172_container_updates.sql"),
    },
    // Containers C2: an update window per machine, and its queue.
    Migration {
        version: 173,
        name: "update_windows",
        sql: include_str!("../migrations/0173_update_windows.sql"),
    },
    // Containers C3: which machine and account each Ghostship runs as.
    Migration {
        version: 174,
        name: "machine_seats",
        sql: include_str!("../migrations/0174_machine_seats.sql"),
    },
    // Containers C3: each machine's stacks (never file text), and notes.
    Migration {
        version: 175,
        name: "stacks",
        sql: include_str!("../migrations/0175_stacks.sql"),
    },
    // Stacks security review: the folders a stack may mount.
    Migration {
        version: 176,
        name: "stack_bind_roots",
        sql: include_str!("../migrations/0176_stack_bind_roots.sql"),
    },
    // Containers C4: redeploying a stack from Git, and its two alerts.
    Migration {
        version: 177,
        name: "stack_git",
        sql: include_str!("../migrations/0177_stack_git.sql"),
    },
    // Containers C4: two scheduled jobs in the update window, and their alert.
    Migration {
        version: 178,
        name: "container_jobs",
        sql: include_str!("../migrations/0178_container_jobs.sql"),
    },
    // DNS checks of more than addresses (0.0.4, task 23).
    Migration {
        version: 179,
        name: "dns_records",
        sql: include_str!("../migrations/0179_dns_records.sql"),
    },
    // The Status page with many checks (0.0.4, #521).
    Migration {
        version: 180,
        name: "uptime_index",
        sql: include_str!("../migrations/0180_uptime_index.sql"),
    },
    // Themes made in the browser (0.0.5, stage 1).
    Migration {
        version: 181,
        name: "theme_templates",
        sql: include_str!("../migrations/0181_theme_templates.sql"),
    },
    // The certificate a device shows on its https ports (S1, 0.0.5).
    Migration {
        version: 182,
        name: "device_certificates",
        sql: include_str!("../migrations/0182_device_certificates.sql"),
    },
    // Which device is on which switch port, read over SNMP (S2, 0.0.5).
    Migration {
        version: 183,
        name: "switch_ports",
        sql: include_str!("../migrations/0183_switch_ports.sql"),
    },
    // Telnet or an open Docker API on a device (S3, 0.0.5).
    Migration {
        version: 184,
        name: "device_exposed",
        sql: include_str!("../migrations/0184_device_exposed.sql"),
    },
    // Why a switch couldn't be read over SNMP (S6, 0.0.5).
    Migration {
        version: 185,
        name: "switch_problems",
        sql: include_str!("../migrations/0185_switch_problems.sql"),
    },
    // Default's summary at the top of a dashboard can be turned off (0.0.5).
    Migration {
        version: 186,
        name: "board_top_off",
        sql: include_str!("../migrations/0186_board_top_off.sql"),
    },
    // The virtual machines of a libvirt host (S4, 0.0.5).
    Migration {
        version: 187,
        name: "machine_vms",
        sql: include_str!("../migrations/0187_machine_vms.sql"),
    },
    // What an invite chose for each app account it makes (Invites, 0.0.5).
    Migration {
        version: 188,
        name: "invite_app_options",
        sql: include_str!("../migrations/0188_invite_app_options.sql"),
    },
    // Why a check failed, and when each https check's certificate runs out
    // (Status, 0.0.5). Number 189 was handed out for this branch.
    Migration {
        version: 189,
        name: "check_reasons_and_certificates",
        sql: include_str!("../migrations/0189_check_reasons_and_certificates.sql"),
    },
    // Steps before joining, must-click and sets of steps (Join pages, 0.0.5).
    Migration {
        version: 190,
        name: "join_pages",
        sql: include_str!("../migrations/0190_join_pages.sql"),
    },
    // Tracearr support taken out; saved connections to it are removed.
    Migration {
        version: 191,
        name: "remove_tracearr",
        sql: include_str!("../migrations/0191_remove_tracearr.sql"),
    },
    // Each sweep's run, for Network's Scan tab (Scanopy port, P3, 0.0.5).
    Migration {
        version: 192,
        name: "scan_runs",
        sql: include_str!("../migrations/0192_scan_runs.sql"),
    },
    // Homarr's own "Homarr Docs" search engine is taken away.
    Migration {
        version: 193,
        name: "remove_homarr_docs_engine",
        sql: include_str!("../migrations/0193_remove_homarr_docs_engine.sql"),
    },
    // A heartbeat's start and fail signals and its ping log (Status, 0.0.5).
    Migration {
        version: 194,
        name: "heartbeat_pings",
        sql: include_str!("../migrations/0194_heartbeat_pings.sql"),
    },
    // The address people open an app at, for a connection with no gate
    // (Invites P4).
    Migration {
        version: 195,
        name: "connection_public_address",
        sql: include_str!("../migrations/0195_connection_public_address.sql"),
    },
    // A full scan run (Network's Scan, P3, 0.0.5).
    Migration {
        version: 196,
        name: "scan_runs_full",
        sql: include_str!("../migrations/0196_scan_runs_full.sql"),
    },
    // What a new invite starts with for each app (Invites).
    Migration {
        version: 197,
        name: "connection_invite_defaults",
        sql: include_str!("../migrations/0197_connection_invite_defaults.sql"),
    },
    Migration {
        version: 198,
        name: "drive_notes",
        sql: include_str!("../migrations/0198_drive_notes.sql"),
    },
    Migration {
        version: 199,
        name: "drive_attributes",
        sql: include_str!("../migrations/0199_drive_attributes.sql"),
    },
    Migration {
        version: 200,
        name: "host_details",
        sql: include_str!("../migrations/0200_host_details.sql"),
    },
    Migration {
        version: 201,
        name: "top_bar_style",
        sql: include_str!("../migrations/0201_top_bar_style.sql"),
    },
    // What Ghostship found at a socket it may not open (#549).
    Migration {
        version: 202,
        name: "containers_problem_facts",
        sql: include_str!("../migrations/0202_containers_problem_facts.sql"),
    },
    // Activity is a menu item (2026-12-18).
    Migration {
        version: 203,
        name: "menu_activity",
        sql: include_str!("../migrations/0203_menu_activity.sql"),
    },
    Migration {
        version: 204,
        name: "machine_hours",
        sql: include_str!("../migrations/0204_machine_hours.sql"),
    },
    Migration {
        version: 205,
        name: "default_globe",
        sql: include_str!("../migrations/0205_default_globe.sql"),
    },
    Migration {
        version: 206,
        name: "look_motion",
        sql: include_str!("../migrations/0206_look_motion.sql"),
    },
    Migration {
        version: 207,
        name: "stream_places",
        sql: include_str!("../migrations/0207_stream_places.sql"),
    },
    Migration {
        version: 208,
        name: "map_places",
        sql: include_str!("../migrations/0208_map_places.sql"),
    },
    Migration {
        version: 209,
        name: "pirate_to_kraken",
        sql: include_str!("../migrations/0209_pirate_to_kraken.sql"),
    },
    // Boards with the old ten columns get twenty, looking the same.
    Migration {
        version: 210,
        name: "finer_old_boards",
        sql: include_str!("../migrations/0210_finer_old_boards.sql"),
    },
    // Paper and Plain are removed: their looks move to Default.
    Migration {
        version: 211,
        name: "paper_plain_to_default",
        sql: include_str!("../migrations/0211_paper_plain_to_default.sql"),
    },
    // Kraken and Bloodtide are Pirate's light and dark sides.
    Migration {
        version: 212,
        name: "pirate_with_two_sides",
        sql: include_str!("../migrations/0212_pirate_with_two_sides.sql"),
    },
    // The 5 and 15 minute load and the file cache, kept in each reading.
    Migration {
        version: 213,
        name: "more_host_figures",
        sql: include_str!("../migrations/0213_more_host_figures.sql"),
    },
    // Each container's use minute by minute for a day, for the Logs overview.
    Migration {
        version: 214,
        name: "container_minutes",
        sql: include_str!("../migrations/0214_container_minutes.sql"),
    },
    // Container network averages leave out readings the engine gave no count for.
    Migration {
        version: 215,
        name: "container_network_readings",
        sql: include_str!("../migrations/0215_container_network_readings.sql"),
    },
    // A heartbeat can be paused and edited.
    Migration {
        version: 216,
        name: "heartbeat_edit",
        sql: include_str!("../migrations/0216_heartbeat_edit.sql"),
    },
    Migration {
        version: 217,
        name: "heartbeat_schedule",
        sql: include_str!("../migrations/0217_heartbeat_schedule.sql"),
    },
    Migration {
        version: 218,
        name: "heartbeat_stuck",
        sql: include_str!("../migrations/0218_heartbeat_stuck.sql"),
    },
    Migration {
        version: 219,
        name: "heartbeat_ping_details",
        sql: include_str!("../migrations/0219_heartbeat_ping_details.sql"),
    },
    Migration {
        version: 220,
        name: "heartbeat_days",
        sql: include_str!("../migrations/0220_heartbeat_days.sql"),
    },
    Migration {
        version: 221,
        name: "monitor_json_value",
        sql: include_str!("../migrations/0221_monitor_json_value.sql"),
    },
    Migration {
        version: 222,
        name: "monitor_proxy",
        sql: include_str!("../migrations/0222_monitor_proxy.sql"),
    },
    // An admin's own limit for one SMART reading of one drive (#593).
    Migration {
        version: 223,
        name: "drive_limits",
        sql: include_str!("../migrations/0223_drive_limits.sql"),
    },
    Migration {
        version: 224,
        name: "database_checks",
        sql: include_str!("../migrations/0224_database_checks.sql"),
    },
    // How the file with a host's drive health was, reading by reading.
    Migration {
        version: 225,
        name: "drives_read",
        sql: include_str!("../migrations/0225_drives_read.sql"),
    },
    Migration {
        version: 226,
        name: "container_disk",
        sql: include_str!("../migrations/0226_container_disk.sql"),
    },
    Migration {
        version: 227,
        name: "check_badges",
        sql: include_str!("../migrations/0227_check_badges.sql"),
    },
    Migration {
        version: 228,
        name: "graph_numbers",
        sql: include_str!("../migrations/0228_graph_numbers.sql"),
    },
    Migration {
        version: 229,
        name: "alert_sound",
        sql: include_str!("../migrations/0229_alert_sound.sql"),
    },
    Migration {
        version: 230,
        name: "network_apps",
        sql: include_str!("../migrations/0230_network_apps.sql"),
    },
    Migration {
        version: 231,
        name: "network_notes_links",
        sql: include_str!("../migrations/0231_network_notes_links.sql"),
    },
    Migration {
        version: 232,
        name: "network_tags",
        sql: include_str!("../migrations/0232_network_tags.sql"),
    },
    Migration {
        version: 233,
        name: "network_past_map",
        sql: include_str!("../migrations/0233_network_past_map.sql"),
    },
    Migration {
        version: 234,
        name: "network_shares",
        sql: include_str!("../migrations/0234_network_shares.sql"),
    },
    Migration {
        version: 235,
        name: "query_graphs",
        sql: include_str!("../migrations/0235_query_graphs.sql"),
    },
    Migration {
        version: 236,
        name: "account_map_layout",
        sql: include_str!("../migrations/0236_account_map_layout.sql"),
    },
    Migration {
        version: 237,
        name: "admin_acted",
        sql: include_str!("../migrations/0237_admin_acted.sql"),
    },
    Migration {
        version: 238,
        name: "waiting_limits",
        sql: include_str!("../migrations/0238_waiting_limits.sql"),
    },
    Migration {
        version: 239,
        name: "quiet_hours",
        sql: include_str!("../migrations/0239_quiet_hours.sql"),
    },
    Migration {
        version: 240,
        name: "camera_zones",
        sql: include_str!("../migrations/0240_camera_zones.sql"),
    },
    Migration {
        version: 241,
        name: "container_opacity",
        sql: include_str!("../migrations/0241_container_opacity.sql"),
    },
    Migration {
        version: 242,
        name: "held_told",
        sql: include_str!("../migrations/0242_held_told.sql"),
    },
    Migration {
        version: 243,
        name: "app_opened",
        sql: include_str!("../migrations/0243_app_opened.sql"),
    },
    Migration {
        version: 244,
        name: "package_dark_picture",
        sql: include_str!("../migrations/0244_package_dark_picture.sql"),
    },
    Migration {
        version: 245,
        name: "alert_thing",
        sql: include_str!("../migrations/0245_alert_thing.sql"),
    },
    // Security updates, a restarted host, a new Bottleship, a slower link
    // (0.0.6).
    Migration {
        version: 246,
        name: "alert_kinds",
        sql: include_str!("../migrations/0246_alert_kinds.sql"),
    },
    // Slow apps, a disk that fills up, and one's own new sign-ins (0.0.6).
    Migration {
        version: 247,
        name: "alert_kinds_2",
        sql: include_str!("../migrations/0247_alert_kinds_2.sql"),
    },
    // Chosen devices, requests in Seerr and the weekly summary (0.0.6).
    Migration {
        version: 248,
        name: "alert_kinds_3",
        sql: include_str!("../migrations/0248_alert_kinds_3.sql"),
    },
    // Full themes downloaded from the signed list (0.0.6).
    Migration {
        version: 249,
        name: "downloaded_themes",
        sql: include_str!("../migrations/0249_downloaded_themes.sql"),
    },
    // Versions and project page behind a waiting update (0.0.6).
    Migration {
        version: 250,
        name: "update_change",
        sql: include_str!("../migrations/0250_update_change.sql"),
    },
    // Default's glow around a dashboard's widgets can be turned off.
    Migration {
        version: 251,
        name: "board_glow_off",
        sql: include_str!("../migrations/0251_board_glow_off.sql"),
    },
    // Checks an admin removed from an app or a website stay removed.
    Migration {
        version: 252,
        name: "removed_checks",
        sql: include_str!("../migrations/0252_removed_checks.sql"),
    },
    Migration {
        version: 253,
        name: "check_group_parents",
        sql: include_str!("../migrations/0253_check_group_parents.sql"),
    },
    Migration {
        version: 254,
        name: "rows_a_page",
        sql: include_str!("../migrations/0254_rows_a_page.sql"),
    },
    // "Update Ghostship": each host's update of its own Ghostship.
    Migration {
        version: 255,
        name: "ghostship_updates",
        sql: include_str!("../migrations/0255_ghostship_updates.sql"),
    },
    // Apps an admin chose the letter for, so no icon is looked for.
    Migration {
        version: 256,
        name: "letter_chosen",
        sql: include_str!("../migrations/0256_letter_chosen.sql"),
    },
    // What the update window leaves alone after a put-back.
    Migration {
        version: 257,
        name: "update_held_back",
        sql: include_str!("../migrations/0257_update_held_back.sql"),
    },
];

/// Rust code a migration needs after its SQL, run in the same transaction so
/// both are saved or neither is. Only for what SQL does badly.
type RustStep = fn(&rusqlite::Transaction<'_>) -> rusqlite::Result<()>;

fn rust_step(version: i64) -> Option<RustStep> {
    match version {
        // Old tiles go to the first free cell of the new grid.
        86 => Some(crate::boards::convert_dashboards),
        // Which addresses are Google's is decided in Rust (search::is_google).
        93 => Some(crate::search::remove_google),
        _ => None,
    }
}

/// The newest database layout this Bottleship knows (its last migration). A
/// backup made with a newer one is refused, like a newer database.
pub fn known_layout() -> i64 {
    MIGRATIONS.last().map_or(0, |migration| migration.version)
}

#[derive(Clone, Copy)]
struct Migration {
    version: i64,
    name: &'static str,
    sql: &'static str,
}

#[derive(Debug)]
pub enum DbError {
    /// The data folder can't be used. The message is shown to the person
    /// installing Bottleship, so it must say what to do next.
    DataDir {
        path: PathBuf,
        reason: String,
    },
    Open(rusqlite::Error),
    Migrate {
        version: i64,
        source: rusqlite::Error,
    },
    /// After a layout change, a row points at one that isn't there. Nothing
    /// should cause this; it stops Bottleship rather than run on broken data.
    BrokenLinks(i64),
    /// The database was written by a newer Bottleship than this one.
    NewerDatabase {
        found: i64,
        known: i64,
    },
    /// The database has a change under the same number but another name,
    /// written by a different build of Bottleship.
    OtherBuildDatabase {
        version: i64,
        found: String,
        expected: &'static str,
    },
    Query(rusqlite::Error),
    /// The database has been closed (Bottleship is shutting down).
    Closed,
    /// The helper thread running a database call stopped unexpectedly.
    Interrupted,
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DataDir { path, reason } => {
                write!(f, "can't use the data folder {}: {reason}", path.display())
            }
            Self::Open(error) => write!(f, "can't open the database: {error}"),
            Self::Migrate { version, source } => write!(
                f,
                "can't update the database layout (change number {version}): {source}"
            ),
            Self::NewerDatabase { found, known } => write!(
                f,
                "this database was last used by a newer version of Bottleship (layout {found}; this version knows up to {known}). Update Bottleship, or restore a backup made with this version."
            ),
            Self::OtherBuildDatabase {
                version,
                found,
                expected,
            } => write!(
                f,
                "this database was used by a different build of Bottleship: its layout change {version} is \"{found}\", but this version's is \"{expected}\". Restore a backup made with this version, or start with a new data folder."
            ),
            Self::BrokenLinks(count) => write!(
                f,
                "after updating the database layout, {count} rows point at rows that don't exist. Restore a backup, and report this as a bug."
            ),
            Self::Query(error) => write!(f, "database error: {error}"),
            Self::Closed => write!(f, "the database is closed"),
            Self::Interrupted => write!(f, "a database task stopped unexpectedly"),
        }
    }
}

impl std::error::Error for DbError {}

/// How many read-only connections serve [`Db::read`] at once.
const READERS: usize = 4;

/// A handle to the database. Cheap to clone; all clones share the same
/// connections: one that writes ([`Db::call`]), and a few read-only ones
/// ([`Db::read`]) that run alongside it and each other (issue #12). SQLite
/// in WAL mode lets many readers work while one writer does, each reader
/// seeing the database as it was when its read began.
#[derive(Clone)]
pub struct Db {
    connection: Arc<Mutex<Option<Connection>>>,
    /// The one place at the writer, waited for before a helper thread is
    /// taken ([`Db::call`]). First come, first served.
    writing: Arc<tokio::sync::Semaphore>,
    readers: Arc<Readers>,
    /// The database file, for a connection of its own ([`Db::on_own_connection`]).
    path: Arc<std::path::PathBuf>,
    /// The data folder, for what lives beside the database (website files).
    data_dir: Arc<std::path::PathBuf>,
}

impl Db {
    /// The data folder this database lives in.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Runs `work` on one of the read-only connections, alongside other
    /// reads and the writer. Anything that changes the database fails there
    /// ("attempt to write a readonly database"), so a write can't slip in.
    /// `work` runs inside one read transaction: everything it reads is from
    /// the same moment.
    pub async fn read<F, R>(&self, work: F) -> Result<R, DbError>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<R> + Send + 'static,
        R: Send + 'static,
    {
        let readers = Arc::clone(&self.readers);
        // At most READERS reads at once; a permit means a free connection.
        let permit = Arc::clone(&readers.permits)
            .acquire_owned()
            .await
            .map_err(|_| DbError::Closed)?;
        tokio::task::spawn_blocking(move || {
            for slot in &readers.slots {
                let mut guard = match slot.try_lock() {
                    Ok(guard) => guard,
                    // A poisoned lock only means an earlier read panicked;
                    // dropping its transaction rolled back any read state.
                    Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
                    Err(std::sync::TryLockError::WouldBlock) => continue,
                };
                let connection = guard.as_mut().ok_or(DbError::Closed)?;
                let transaction = connection.transaction().map_err(DbError::Query)?;
                let result = work(&transaction).map_err(DbError::Query)?;
                // Nothing to save: ending the read lets the WAL file shrink.
                transaction.finish().map_err(DbError::Query)?;
                // Release the slot lock before the semaphore permit wakes the next reader.
                drop(guard);
                drop(permit);
                return Ok(result);
            }
            Err(DbError::Interrupted)
        })
        .await
        .map_err(|_| DbError::Interrupted)?
    }

    /// Runs `work` on a connection opened just for it, so long work that
    /// only reads (a backup's `VACUUM INTO`, which SQLite won't run on a
    /// read-only connection) holds up neither the writer nor the readers.
    /// Never for writes: those go through [`Db::call`].
    pub async fn on_own_connection<F, R>(&self, work: F) -> Result<R, DbError>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<R> + Send + 'static,
        R: Send + 'static,
    {
        if self.readers.permits.is_closed() {
            return Err(DbError::Closed);
        }
        let path = Arc::clone(&self.path);
        tokio::task::spawn_blocking(move || {
            let connection = connect(&path).map_err(DbError::Query)?;
            work(&connection).map_err(DbError::Query)
        })
        .await
        .map_err(|_| DbError::Interrupted)?
    }

    /// Runs `work` against the database on a helper thread, on the one
    /// connection that may write. Use [`Db::read`] when nothing changes.
    ///
    /// Waiting for the writer takes no helper thread, so reads, which need
    /// one, go on however many writes wait. The wait is a task of its own:
    /// `work` is still done when the caller goes away meanwhile (a closed
    /// browser, a time limit), so what was already done outside the database
    /// is always written down. Never call this from inside `work`: it would
    /// wait for itself. And as the wait is a task, the runtime must keep
    /// turning: never block a one-thread runtime on a write's answer.
    pub async fn call<F, R>(&self, work: F) -> Result<R, DbError>
    where
        F: FnOnce(&mut Connection) -> rusqlite::Result<R> + Send + 'static,
        R: Send + 'static,
    {
        let shared = Arc::clone(&self.connection);
        let writing = Arc::clone(&self.writing);
        tokio::spawn(async move {
            let turn = writing.acquire_owned().await.map_err(|_| DbError::Closed)?;
            tokio::task::spawn_blocking(move || {
                // Given back last, once the connection is free again.
                let _turn = turn;
                // A poisoned lock only means another call panicked; SQLite itself
                // rolls back unfinished work, so the connection is still usable.
                let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                let connection = guard.as_mut().ok_or(DbError::Closed)?;
                work(connection).map_err(DbError::Query)
            })
            .await
            .map_err(|_| DbError::Interrupted)?
        })
        .await
        .map_err(|_| DbError::Interrupted)?
    }

    /// Closes the database, once the writes already waiting are done. After a
    /// clean close the data folder holds just the one database file. Later
    /// calls on any clone return [`DbError::Closed`].
    pub async fn close(&self) {
        let shared = Arc::clone(&self.connection);
        let readers = Arc::clone(&self.readers);
        readers.permits.close();
        // Behind the writes that came first. It is never closed, so this
        // can't fail.
        let turn = Arc::clone(&self.writing).acquire_owned().await;
        // If the helper thread can't run there is nothing left to tidy up.
        let _ = tokio::task::spawn_blocking(move || {
            // Readers first: the writer, closing last, tidies the WAL away.
            for slot in &readers.slots {
                drop(slot.lock().unwrap_or_else(PoisonError::into_inner).take());
            }
            let connection = shared.lock().unwrap_or_else(PoisonError::into_inner).take();
            drop(connection);
            drop(turn);
        })
        .await;
    }
}

/// The read-only connections, and how many are free.
struct Readers {
    slots: Vec<Mutex<Option<Connection>>>,
    permits: Arc<tokio::sync::Semaphore>,
}

fn connect_reader(path: &Path) -> rusqlite::Result<Connection> {
    use rusqlite::OpenFlags;
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_URI,
    )?;
    connection.busy_timeout(Duration::from_secs(5))?;
    connection.pragma_update(None, "query_only", "ON")?;
    Ok(connection)
}

/// Makes the data folder ready to use, before the database opens.
///
/// Decided (2026-11-10): a missing folder is created rather than refused.
/// Because a typo in `BOTTLESHIP_DATA_DIR` would then quietly start an empty Bottleship
/// somewhere unexpected, creating a folder is always announced.
///
/// Runs once at start-up. Returning `Err(DbError::DataDir { .. })` stops Bottleship
/// with that message.
pub fn prepare_data_dir(path: &Path) -> Result<(), DbError> {
    let failure = |reason: String| DbError::DataDir {
        path: path.to_path_buf(),
        reason,
    };

    if path.exists() && !path.is_dir() {
        return Err(failure(
            "it is a file, not a folder. Point BOTTLESHIP_DATA_DIR at a folder.".to_string(),
        ));
    }

    if !path.exists() {
        std::fs::create_dir_all(path).map_err(|error| {
            failure(format!(
                "it does not exist and could not be created ({error}). Create it yourself or point BOTTLESHIP_DATA_DIR somewhere else."
            ))
        })?;
        // Bottleship's own: other users on the host can't look in (#221).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(
                |error| {
                    failure(format!(
                        "it was made, but couldn't be made private ({error})."
                    ))
                },
            )?;
        }
        println!(
            "Created a new, empty data folder at {}. If you expected your existing data here, stop Bottleship and check BOTTLESHIP_DATA_DIR.",
            path.display()
        );
    }

    // Find out now whether Bottleship may write here, rather than failing later
    // with a vaguer database error.
    let probe = path.join(".bottleship-write-test");
    std::fs::write(&probe, b"").map_err(|error| {
        failure(format!(
            "Bottleship is not allowed to write to it ({error}). Check the folder's owner and permissions."
        ))
    })?;
    // Leaving the empty probe behind is harmless, so a failed delete isn't fatal.
    let _ = std::fs::remove_file(&probe);

    Ok(())
}

/// Opens (creating if needed) the database file and brings its layout up to date.
pub async fn open(config: &Config) -> Result<Db, DbError> {
    let data_dir = config.data_dir.clone();
    let database_path = config.database_path();
    let folder = data_dir.clone();

    let path = database_path.clone();
    let (connection, readers) = tokio::task::spawn_blocking(move || {
        prepare_data_dir(&folder)?;
        start_from_template(&database_path);
        let mut connection = connect(&database_path).map_err(DbError::Open)?;
        // A transaction on the writer takes the write lock as it begins, and
        // waits for it (#640). Begun as a read, it fails at once when it comes
        // to write if anything else has saved in between, such as a command
        // run on the server.
        connection.set_transaction_behavior(TransactionBehavior::Immediate);
        migrate(&mut connection)?;
        // Every save from here on notes the apps that need an icon (#673).
        crate::icons::queue::watch(&connection).map_err(DbError::Open)?;
        // Opened after the layout is up to date, and after WAL is on.
        let readers = (0..READERS)
            .map(|_| connect_reader(&database_path).map(|reader| Mutex::new(Some(reader))))
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(DbError::Open)?;
        keep_private(&database_path);
        Ok::<_, DbError>((connection, readers))
    })
    .await
    .map_err(|_| DbError::Interrupted)??;

    Ok(Db {
        connection: Arc::new(Mutex::new(Some(connection))),
        writing: Arc::new(tokio::sync::Semaphore::new(1)),
        readers: Arc::new(Readers {
            slots: readers,
            permits: Arc::new(tokio::sync::Semaphore::new(READERS)),
        }),
        path: Arc::new(path),
        data_dir: Arc::new(data_dir),
    })
}

/// Makes the database and its WAL files readable by Bottleship only (#221):
/// they hold password hashes, emails and the network map. A file that
/// can't be changed (a read-only bind mount, say) is said, not fatal.
fn keep_private(database: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut paths = vec![database.to_path_buf()];
        for end in ["-wal", "-shm"] {
            let mut name = database.as_os_str().to_os_string();
            name.push(end);
            paths.push(std::path::PathBuf::from(name));
        }
        for path in paths.iter().filter(|path| path.exists()) {
            if let Err(error) =
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            {
                eprintln!("{} couldn't be made private: {error}", path.display());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = database;
}

fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let connection = Connection::open(path)?;
    // Wait briefly for a busy database instead of failing straight away.
    connection.busy_timeout(Duration::from_secs(5))?;
    // WAL keeps the file safe if Bottleship is killed in the middle of a save.
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    // Off by default in SQLite; without it, links between tables aren't checked.
    connection.pragma_update(None, "foreign_keys", "ON")?;
    // Keep temp tables in RAM so VACUUM INTO works even without a writable temp folder.
    connection.pragma_update(None, "temp_store", "MEMORY")?;
    Ok(connection)
}

/// Applies every layout change this database hasn't had yet. Each change and
/// the note that it was applied are saved together, so a crash can't leave a
/// change half done.
pub(crate) fn migrate(connection: &mut Connection) -> Result<(), DbError> {
    if cfg!(debug_assertions)
        && is_empty_memory(connection)
        && let Some(template) = migrated_template()
    {
        let mut data = template.as_slice();
        // A failed copy leaves the database empty, so the full migration runs below.
        let _ =
            connection.deserialize_read_exact(rusqlite::MAIN_DB, &mut data, template.len(), false);
    }
    // On a copy, this only checks that every migration is there.
    migrate_with(connection, MIGRATIONS)
}

/// A database with every migration applied, made once per process, for
/// test and development builds only (`debug_assertions`). Replaying all
/// migrations takes over a second, and the tests make thousands of fresh
/// databases; copying this one takes a millisecond. Release builds never
/// use it: they always migrate step by step.
fn migrated_template() -> Option<&'static Vec<u8>> {
    static TEMPLATE: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    TEMPLATE
        .get_or_init(|| {
            let mut connection = Connection::open_in_memory().ok()?;
            connection.pragma_update(None, "foreign_keys", "ON").ok()?;
            connection
                .pragma_update(None, "temp_store", "MEMORY")
                .ok()?;
            migrate_with(&mut connection, MIGRATIONS).ok()?;
            let data = connection.serialize(rusqlite::MAIN_DB).ok()?;
            Some(data.to_vec())
        })
        .as_ref()
}

/// True for a brand-new in-memory database with nothing in it yet.
fn is_empty_memory(connection: &Connection) -> bool {
    let in_memory = connection.path().is_none_or(str::is_empty);
    in_memory
        && connection
            .query_row("SELECT count(*) FROM sqlite_schema", [], |row| {
                row.get::<_, i64>(0)
            })
            .is_ok_and(|count| count == 0)
}

/// Writes the migrated template as a new database file, in test and
/// development builds only; see [`migrated_template`]. Leaves nothing
/// behind if it fails, so the normal migration runs instead.
fn start_from_template(path: &Path) {
    if !cfg!(debug_assertions) || path.exists() {
        return;
    }
    if let Some(template) = migrated_template()
        && std::fs::write(path, template).is_err()
    {
        let _ = std::fs::remove_file(path);
    }
}

/// Migrates only up to `version`, for tests of a later migration.
#[cfg(test)]
pub(crate) fn migrate_to(connection: &mut Connection, version: i64) -> Result<(), DbError> {
    let upto = MIGRATIONS
        .iter()
        .take_while(|migration| migration.version <= version)
        .count();
    migrate_with(connection, &MIGRATIONS[..upto])
}

fn migrate_with(connection: &mut Connection, migrations: &[Migration]) -> Result<(), DbError> {
    let setup = |source| DbError::Migrate { version: 0, source };

    connection
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                 version    INTEGER PRIMARY KEY NOT NULL,
                 name       TEXT NOT NULL,
                 applied_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
             ) STRICT;",
        )
        .map_err(setup)?;

    // Every change already applied, by number and name. A change is applied
    // when its number isn't in the table, not when it is above the highest
    // one: a branch that added a higher number first would otherwise leave a
    // lower one never applied (#325).
    let applied: std::collections::BTreeMap<i64, String> = {
        let mut statement = connection
            .prepare("SELECT version, name FROM schema_migrations")
            .map_err(setup)?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(setup)?;
        rows.collect::<Result<_, _>>().map_err(setup)?
    };

    let known = migrations.last().map_or(0, |migration| migration.version);
    if let Some((&found, _)) = applied.last_key_value().filter(|(v, _)| **v > known) {
        return Err(DbError::NewerDatabase { found, known });
    }
    // The same number with another name was written by a different build
    // (often a test branch). Its tables don't match this version's, and
    // guessing would lose data, so it is refused.
    for migration in migrations {
        if let Some(name) = applied
            .get(&migration.version)
            .filter(|name| *name != migration.name)
        {
            return Err(DbError::OtherBuildDatabase {
                version: migration.version,
                found: name.clone(),
                expected: migration.name,
            });
        }
    }

    // Rebuilding a table (to change a CHECK) needs foreign keys off, or
    // dropping the old table would empty the tables that point at it. They
    // can only be switched outside a transaction; every link is checked
    // before they go back on.
    let missing: Vec<&Migration> = migrations
        .iter()
        .filter(|m| !applied.contains_key(&m.version))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    connection
        .pragma_update(None, "foreign_keys", "OFF")
        .map_err(setup)?;
    let result = apply_each(connection, &missing);
    // Back on whatever happened, so a failed change doesn't leave the
    // connection running without its links checked.
    let back_on = connection
        .pragma_update(None, "foreign_keys", "ON")
        .map_err(setup);
    result.and(back_on)
}

/// Applies each change in its own transaction, in order. A change applied
/// after a higher one (#325) must stand on its own: it may not count on a
/// change numbered below it being newer than one above it.
fn apply_each(connection: &mut Connection, migrations: &[&Migration]) -> Result<(), DbError> {
    for migration in migrations {
        let failed = |source| DbError::Migrate {
            version: migration.version,
            source,
        };
        let transaction = connection.transaction().map_err(failed)?;
        transaction.execute_batch(migration.sql).map_err(failed)?;
        if let Some(step) = rust_step(migration.version) {
            step(&transaction).map_err(failed)?;
        }
        // Checked before the change is saved, so a change that broke a link
        // is undone and not marked as applied: checked only afterwards,
        // Bottleship refused to start once and then ran on the broken links.
        let broken: i64 = transaction
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .map_err(failed)?;
        if broken > 0 {
            return Err(DbError::BrokenLinks(broken));
        }
        transaction
            .execute(
                "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
                (migration.version, migration.name),
            )
            .map_err(failed)?;
        transaction.commit().map_err(failed)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn migration_versions_count_up_from_one() {
        // Nothing may be skipped, repeated or out of order: a number is
        // applied once, and the names say which change it is.
        let mut last = 0;
        for migration in MIGRATIONS {
            assert!(
                migration.version == last + 1,
                "{} is out of order after {last}",
                migration.name
            );
            last = migration.version;
        }
    }

    /// #396: saved lines from before admins-only words, which name who is
    /// watching, are forgotten for the four apps that name people; others
    /// keep theirs.
    #[test]
    fn saved_watchers_are_forgotten() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        migrate_to(&mut connection, 106)?;
        connection.execute_batch(
            "INSERT INTO app_connections (id, name, kind, address, created_at) VALUES
                 (1, 'Films', 'jellyfin', 'http://jf.lan', 0),
                 (2, 'Shows', 'sonarr', 'http://tv.lan', 0);
             INSERT INTO connection_reads (connection_id, kind, address, result, fetched_at) VALUES
                 (1, 'jellyfin', 'http://jf.lan', '{\"lines\":[]}', 0),
                 (2, 'sonarr', 'http://tv.lan', '{\"lines\":[]}', 0);",
        )?;
        migrate(&mut connection)?;
        let result = |id: i64| -> rusqlite::Result<Option<String>> {
            connection.query_row(
                "SELECT result FROM connection_reads WHERE connection_id = ?1",
                [id],
                |row| row.get(0),
            )
        };
        assert_eq!(result(1)?, None);
        assert!(result(2)?.is_some());
        Ok(())
    }

    /// Paper and Plain are removed (2026-12-20): every look on either is
    /// Default with no colour set, other themes and the rest of the look stay,
    /// and a person's own set that only Plain had is cleared.
    #[test]
    fn paper_and_plain_looks_move_to_default() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        migrate_to(&mut connection, 210)?;
        connection.execute_batch(
            "INSERT INTO hub_sites (id, name, position, created) VALUES (2, 'Other', 1, 0);
             INSERT OR REPLACE INTO site_looks (hub_site_id, id, theme, accent, colour_set, version) VALUES
                 (1, 1, 'plain', '#1a4fbf', 'meadow', 3), (1, 2, 'paper', NULL, NULL, 2),
                 (2, 1, 'gothic', NULL, 'raven', 1), (2, 2, 'plain', NULL, 'slate', 1);
             INSERT INTO accounts (id, username, username_key, password_hash, role, created_at, colour_set) VALUES
                 (1, 'Sam', 'sam', 'x', 'admin', 0, 'meadow'), (2, 'Robin', 'robin', 'x', 'member', 0, 'raven');",
        )?;
        migrate(&mut connection)?;
        type LookRow = (i64, i64, String, Option<String>, Option<String>);
        let looks: Vec<LookRow> = connection
            .prepare(
                "SELECT hub_site_id, id, theme, accent, colour_set FROM site_looks
                 ORDER BY hub_site_id, id",
            )?
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let standard = || "standard".to_string();
        assert_eq!(
            looks,
            vec![
                (1, 1, standard(), Some("#1a4fbf".to_string()), None),
                (1, 2, standard(), None, None),
                (2, 1, "gothic".to_string(), None, Some("raven".to_string())),
                (2, 2, standard(), None, None),
            ]
        );
        let sets: Vec<Option<String>> = connection
            .prepare("SELECT colour_set FROM accounts ORDER BY id")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(sets, vec![None, Some("raven".to_string())]);
        Ok(())
    }

    /// Kraken and Bloodtide become Pirate, and so does a look still on the old
    /// Pirate (by way of migration 209), on every site and in both rows; a
    /// person's own set that only Kraken had is cleared, Gothic's stays.
    #[test]
    fn kraken_and_bloodtide_looks_move_to_pirate() -> Result<(), Box<dyn std::error::Error>> {
        type LookRow = (i64, i64, String, Option<String>, Option<String>);
        let looks = |connection: &Connection| -> rusqlite::Result<Vec<LookRow>> {
            connection
                .prepare(
                    "SELECT hub_site_id, id, theme, accent, colour_set FROM site_looks
                     ORDER BY hub_site_id, id",
                )?
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                })?
                .collect()
        };
        let pirate = || "pirate".to_string();
        let mut connection = Connection::open_in_memory()?;
        migrate_to(&mut connection, 211)?;
        connection.execute_batch(
            "INSERT INTO hub_sites (id, name, position, created) VALUES (2, 'Other', 1, 0);
             INSERT OR REPLACE INTO site_looks (hub_site_id, id, theme, accent, colour_set, version) VALUES
                 (1, 1, 'bloodtide', '#1a4fbf', 'blood-moon', 3), (1, 2, 'kraken', NULL, NULL, 2),
                 (2, 1, 'gothic', NULL, 'blood-moon', 1), (2, 2, 'kraken', NULL, 'moonlit-sea', 1);
             INSERT INTO accounts (id, username, username_key, password_hash, role, created_at, colour_set) VALUES
                 (1, 'Sam', 'sam', 'x', 'admin', 0, 'moonlit-sea'), (2, 'Robin', 'robin', 'x', 'member', 0, 'blood-moon');",
        )?;
        migrate(&mut connection)?;
        assert_eq!(
            looks(&connection)?,
            vec![
                (1, 1, pirate(), Some("#1a4fbf".to_string()), None),
                (1, 2, pirate(), None, None),
                (
                    2,
                    1,
                    "gothic".to_string(),
                    None,
                    Some("blood-moon".to_string())
                ),
                (2, 2, pirate(), None, None),
            ]
        );
        let sets: Vec<Option<String>> = connection
            .prepare("SELECT colour_set FROM accounts ORDER BY id")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(sets, vec![None, Some("blood-moon".to_string())]);

        // A site that comes straight from a release that had the old Pirate.
        let mut connection = Connection::open_in_memory()?;
        migrate_to(&mut connection, 208)?;
        connection.execute_batch(
            "INSERT OR REPLACE INTO site_looks (hub_site_id, id, theme, accent, colour_set, version) VALUES
                 (1, 1, 'pirate', NULL, 'blood-moon', 3), (1, 2, 'pirate', NULL, NULL, 2);",
        )?;
        migrate(&mut connection)?;
        assert_eq!(
            looks(&connection)?,
            vec![(1, 1, pirate(), None, None), (1, 2, pirate(), None, None)]
        );
        Ok(())
    }

    /// #518: reports and their replies survive the rebuild, `seen` becomes
    /// `open`, a done report gets a finish time, and a deleted number is
    /// never given to a new report.
    #[test]
    fn the_reports_rebuild_keeps_every_report_and_reply() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut connection = Connection::open_in_memory()?;
        migrate_to(&mut connection, 129)?;
        connection.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at) VALUES
                 (1, 'Sam', 'sam', 'x', 'admin', 0), (2, 'Robin', 'robin', 'x', 'member', 0);
             INSERT INTO reports (id, account_id, kind, title, body, page, version, status, created_at, updated_at) VALUES
                 (1, 2, 'problem', 'One', 'a', '/', '0.0.3', 'new', 10, 10),
                 (2, 2, 'request', 'Two', 'b', '/', '0.0.3', 'seen', 20, 21),
                 (3, 2, 'problem', 'Three', 'c', '/', '0.0.3', 'done', 30, 35);
             INSERT INTO report_replies (report_id, account_id, body, created_at) VALUES
                 (2, 1, 'Looking', 22), (3, 1, 'Fixed', 34);",
        )?;
        migrate(&mut connection)?;
        let statuses: Vec<(i64, String, Option<i64>)> = connection
            .prepare("SELECT id, status, finished_at FROM reports ORDER BY id")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(
            statuses,
            vec![
                (1, "new".to_string(), None),
                (2, "open".to_string(), None),
                (3, "done".to_string(), Some(35)),
            ]
        );
        let replies: i64 = connection.query_row(
            "SELECT COUNT(*) FROM report_replies WHERE side = 'admin' AND entry = 'reply'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(replies, 2);
        // The replies still point at their reports: deleting one takes its replies.
        connection.execute("PRAGMA foreign_keys = ON", [])?;
        connection.execute("DELETE FROM reports WHERE id = 3", [])?;
        let left: i64 =
            connection.query_row("SELECT COUNT(*) FROM report_replies", [], |row| row.get(0))?;
        assert_eq!(left, 1);
        // Number 3 is gone for good: the next report is 4.
        connection.execute(
            "INSERT INTO reports (account_id, kind, title, body, page, version, created_at, updated_at)
             VALUES (2, 'question', 'Four', '', '/', '0.0.3', 40, 40)",
            [],
        )?;
        let next: i64 =
            connection.query_row("SELECT MAX(id) FROM reports", [], |row| row.get(0))?;
        assert_eq!(next, 4);
        Ok(())
    }

    /// The allow list column is made again with room for 64 words (0167):
    /// what was stored is kept, and a list past the old 300 characters fits.
    #[test]
    fn allow_words_room_migration_keeps_lists() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        migrate_to(&mut connection, 166)?;
        connection.execute(
            "INSERT INTO machines (id, name, made_at, allowed) VALUES ('machine-m', 'Box', 0, 'stats,containers')",
            [],
        )?;
        migrate(&mut connection)?;
        let kept: String = connection.query_row(
            "SELECT allowed FROM machines WHERE id = 'machine-m'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(kept, "stats,containers");
        let long = vec!["word"; 300].join(",");
        assert!(long.len() > 300 && long.len() <= 2000);
        connection.execute(
            "UPDATE machines SET allowed = ?1 WHERE id = 'machine-m'",
            [&long],
        )?;
        let too_long = "w".repeat(2001);
        assert!(
            connection
                .execute(
                    "UPDATE machines SET allowed = ?1 WHERE id = 'machine-m'",
                    [&too_long]
                )
                .is_err()
        );
        Ok(())
    }

    /// Every migration applies, in order, on an empty database, and the
    /// time-limited access columns start empty and refuse bad values (#315).
    #[test]
    fn time_limited_access_migration_checks() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        migrate_to(&mut connection, 93)?;
        connection.execute(
            "INSERT INTO accounts (username, username_key, password_hash, role, created_at)
             VALUES ('Sam', 'sam', 'x', 'member', 0)",
            [],
        )?;
        connection.execute(
            "INSERT INTO invites (code_hash, made_at, expires_at) VALUES (x'01', 0, 1)",
            [],
        )?;
        migrate(&mut connection)?;
        let (until, locked, reason, warned): (
            Option<i64>,
            Option<i64>,
            Option<String>,
            Option<i64>,
        ) = connection.query_row(
            "SELECT access_until, locked_at, locked_reason, access_warned_at FROM accounts",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        assert_eq!((until, locked, reason, warned), (None, None, None, None));
        let days: Option<i64> =
            connection.query_row("SELECT access_days FROM invites", [], |row| row.get(0))?;
        assert_eq!(days, None);

        for bad in [0, 3651] {
            assert!(
                connection
                    .execute("UPDATE invites SET access_days = ?1", [bad])
                    .is_err(),
                "{bad} days must be refused"
            );
        }
        connection.execute("UPDATE invites SET access_days = 3650", [])?;
        assert!(
            connection
                .execute("UPDATE accounts SET locked_reason = 'nonsense'", [])
                .is_err()
        );
        connection.execute("UPDATE accounts SET locked_reason = 'ended'", [])?;

        // Admins can't have an end or a lock: set, inserted or promoted.
        assert!(
            connection
                .execute(
                    "INSERT INTO accounts (username, username_key, password_hash, role, created_at, access_until)
                     VALUES ('Boss', 'boss', 'x', 'admin', 0, 5)",
                    [],
                )
                .is_err()
        );
        connection.execute("UPDATE accounts SET access_until = 5", [])?;
        assert!(
            connection
                .execute("UPDATE accounts SET role = 'admin'", [])
                .is_err(),
            "promoting while an end or lock is set is refused"
        );
        connection.execute(
            "UPDATE accounts SET locked_reason = NULL, locked_at = NULL, access_until = NULL",
            [],
        )?;
        connection.execute("UPDATE accounts SET role = 'admin'", [])?;
        assert!(
            connection
                .execute("UPDATE accounts SET access_until = 5", [])
                .is_err()
        );
        assert!(
            connection
                .execute(
                    "UPDATE accounts SET locked_at = 5, locked_reason = 'by_admin'",
                    []
                )
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn removing_tracearr_forgets_its_connections_and_keys() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut connection = Connection::open_in_memory()?;
        migrate_to(&mut connection, 190)?;
        connection.execute_batch(
            "INSERT INTO app_connections (id, name, kind, address, secret, created_at) VALUES
                 (1, 'Watch', 'tracearr', 'http://tr.lan', x'0102', 0),
                 (2, 'Jelly', 'jellyfin', 'http://jf.lan', x'0304', 0);
             INSERT INTO connection_reads (connection_id, kind, address, result, fetched_at)
                 VALUES (1, 'tracearr', 'http://tr.lan', '[]', 0), (2, 'jellyfin', 'http://jf.lan', '[]', 0);
             INSERT INTO dashboards (id, name, position, created_at) VALUES (1, 'Home', 0, 0);
             INSERT INTO tiles (id, dashboard_id, kind, title) VALUES
                 (7, 1, 'widget', 'Old'), (8, 1, 'widget', 'Other'),
                 (9, 1, 'widget', 'Linked');
             INSERT INTO widgets (tile_id, service, fetch_from, secret, result)
                 VALUES (7, 'tracearr', 'http://tr.lan', x'0506', '[]'),
                        (8, 'jellyfin', 'http://jf.lan', x'0708', '[]');
             INSERT INTO widgets (tile_id, service, fetch_from, connection_id)
                 VALUES (9, 'tracearr', 'http://tr.lan', 1);
             INSERT INTO privacy_app_marks (app_key, reason, at)
                 VALUES ('tracearr', 'not used', 0), ('jellyfin', 'not used', 0);",
        )?;
        migrate(&mut connection)?;
        let names: Vec<String> = connection
            .prepare("SELECT name FROM app_connections")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        assert_eq!(names, ["Jelly"]);
        let reads: i64 =
            connection.query_row("SELECT COUNT(*) FROM connection_reads", [], |row| {
                row.get(0)
            })?;
        assert_eq!(reads, 1);
        // The old tile keeps its place but its key is forgotten and it says "unavailable".
        let old: (Option<Vec<u8>>, Option<String>, Option<String>) = connection.query_row(
            "SELECT secret, result, problem FROM widgets WHERE tile_id = 7",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        assert_eq!(old, (None, None, Some("unavailable".to_string())));
        let other: Option<Vec<u8>> =
            connection.query_row("SELECT secret FROM widgets WHERE tile_id = 8", [], |row| {
                row.get(0)
            })?;
        assert!(other.is_some());
        let marks: Vec<String> = connection
            .prepare("SELECT app_key FROM privacy_app_marks")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        assert_eq!(marks, ["jellyfin"]);
        // Migrations run with foreign keys off, so 0191 removes what points at
        // the connection by hand: nothing may be left pointing at nothing
        // (the testbench refused to start on a leftover saved read, 12-18).
        let linked: Option<i64> = connection.query_row(
            "SELECT connection_id FROM widgets WHERE tile_id = 9",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(linked, None);
        let dangling: i64 =
            connection.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })?;
        assert_eq!(dangling, 0);
        Ok(())
    }

    #[test]
    fn migrating_twice_changes_nothing() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        migrate(&mut connection)?;
        migrate(&mut connection)?;

        let rows: i64 =
            connection.query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                row.get(0)
            })?;
        assert_eq!(rows, MIGRATIONS.len() as i64);
        Ok(())
    }

    async fn temporary_db() -> (Db, tempfile::TempDir) {
        let folder = tempfile::tempdir().unwrap();
        let db = open(&Config::with_data_dir(folder.path())).await.unwrap();
        (db, folder)
    }

    /// #640: a save that reads first still writes when something else tries
    /// to save in between. That other writer waits its turn instead.
    #[tokio::test]
    async fn a_second_writer_cannot_fail_a_save_that_read_first() {
        let (db, folder) = temporary_db().await;
        let other = connect(&Config::with_data_dir(folder.path()).database_path()).unwrap();
        // Refused straight away, so the test never waits.
        other.busy_timeout(Duration::ZERO).unwrap();
        let other_saved = db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                transaction.query_row("SELECT COUNT(*) FROM settings", [], |row| {
                    row.get::<_, i64>(0)
                })?;
                let other_saved = other.execute(
                    "INSERT INTO settings (key, value) VALUES ('other', 'x')",
                    [],
                );
                transaction
                    .execute("INSERT INTO settings (key, value) VALUES ('ours', 'x')", [])?;
                transaction.commit()?;
                Ok(other_saved.is_ok())
            })
            .await
            .unwrap();
        assert!(!other_saved, "the other writer got in mid-save");
    }

    /// Reads don't wait for a slow write, nor for each other (issue #12).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn reads_go_on_while_the_writer_is_busy() {
        let (db, _folder) = temporary_db().await;
        // The write keeps hold of the writer until the reads are back, so the
        // test asks who waited for whom, not how fast this machine is.
        let (holding, held) = tokio::sync::oneshot::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let writer = db.clone();
        let slow_write = tokio::spawn(async move {
            writer
                .call(move |connection| {
                    connection
                        .execute("INSERT INTO settings (key, value) VALUES ('slow', 'x')", [])?;
                    let _ = holding.send(());
                    // Only a read stuck behind this write lets the time run out.
                    Ok(released.recv_timeout(Duration::from_secs(60)).is_ok())
                })
                .await
        });
        held.await.unwrap();
        let reads = (0..8).map(|_| {
            let db = db.clone();
            tokio::spawn(async move {
                db.read(|connection| {
                    connection.query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                        row.get::<_, i64>(0)
                    })
                })
                .await
            })
        });
        for read in reads {
            assert!(read.await.unwrap().unwrap() > 0);
        }
        // The writer has gone already if the reads had to wait for it.
        let _ = release.send(());
        assert!(
            slow_write.await.unwrap().unwrap(),
            "reads waited for the writer"
        );
        // Once written, readers see it.
        let seen: i64 = db
            .read(|connection| {
                connection.query_row(
                    "SELECT COUNT(*) FROM settings WHERE key = 'slow'",
                    [],
                    |row| row.get(0),
                )
            })
            .await
            .unwrap();
        assert_eq!(seen, 1);
    }

    /// Writes waiting for the writer take no helper thread, so reads go on
    /// however many wait; and each is still done, in the order they came,
    /// though nobody waits for its answer any more.
    #[test]
    fn waiting_writes_leave_the_reads_their_threads_and_are_all_done() {
        const THREADS: usize = 4;
        const WAITING: i64 = 40;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(THREADS)
            .build()
            .unwrap();
        runtime.block_on(async {
            let (db, _folder) = temporary_db().await;
            let (holding, held) = tokio::sync::oneshot::channel();
            let (release, released) = std::sync::mpsc::channel::<()>();
            let writer = db.clone();
            let slow_write = tokio::spawn(async move {
                writer
                    .call(move |_| {
                        let _ = holding.send(());
                        // Only a read stuck behind the writes lets the time run out.
                        Ok(released.recv_timeout(Duration::from_secs(60)).is_ok())
                    })
                    .await
            });
            held.await.unwrap();
            let waiting: Vec<_> = (0..WAITING)
                .map(|number| {
                    let db = db.clone();
                    tokio::spawn(async move {
                        db.call(move |connection| {
                            connection.execute(
                                "INSERT INTO settings (key, value) VALUES ('waited-' || ?1, ?1)",
                                [number],
                            )
                        })
                        .await
                    })
                })
                .collect();
            // On this one thread, each turn lets every task go as far as it can.
            for _ in 0..10 {
                tokio::task::yield_now().await;
            }
            let read = db
                .read(|connection| connection.query_row("SELECT 1", [], |row| row.get::<_, i64>(0)))
                .await;
            assert_eq!(read.unwrap(), 1);
            // Their callers go away while they wait.
            for task in &waiting {
                task.abort();
            }
            for task in waiting {
                assert!(task.await.unwrap_err().is_cancelled());
            }
            let _ = release.send(());
            assert!(
                slow_write.await.unwrap().unwrap(),
                "the read waited for the writer"
            );
            // This one came last, so all the others are done by now.
            let done: Vec<i64> = db
                .call(|connection| {
                    connection
                        .prepare(
                            "SELECT CAST(value AS INTEGER) FROM settings
                             WHERE key LIKE 'waited-%' ORDER BY rowid",
                        )?
                        .query_map([], |row| row.get(0))?
                        .collect()
                })
                .await
                .unwrap();
            assert_eq!(done, (0..WAITING).collect::<Vec<_>>());
        });
    }

    /// Closing lets the writes already waiting go first.
    #[tokio::test]
    async fn closing_waits_for_the_writes_before_it() {
        let (db, folder) = temporary_db().await;
        let (holding, held) = tokio::sync::oneshot::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let writer = db.clone();
        let slow_write = tokio::spawn(async move {
            writer
                .call(move |_| {
                    let _ = holding.send(());
                    Ok(released.recv_timeout(Duration::from_secs(60)).is_ok())
                })
                .await
        });
        held.await.unwrap();
        let writer = db.clone();
        let waiting = tokio::spawn(async move {
            writer
                .call(|connection| {
                    connection.execute("INSERT INTO settings (key, value) VALUES ('last', 'x')", [])
                })
                .await
        });
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        let closer = db.clone();
        let closing = tokio::spawn(async move { closer.close().await });
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        let _ = release.send(());
        assert!(slow_write.await.unwrap().unwrap());
        assert_eq!(waiting.await.unwrap().unwrap(), 1);
        closing.await.unwrap();
        assert!(matches!(db.call(|_| Ok(())).await, Err(DbError::Closed)));
        let again = connect(&Config::with_data_dir(folder.path()).database_path()).unwrap();
        let kept: i64 = again
            .query_row(
                "SELECT COUNT(*) FROM settings WHERE key = 'last'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(kept, 1);
    }

    /// A read can never change anything.
    #[tokio::test]
    async fn readers_refuse_to_write() {
        let (db, _folder) = temporary_db().await;
        let tried = db
            .read(|connection| {
                connection.execute("INSERT INTO settings (key, value) VALUES ('no', 'x')", [])
            })
            .await;
        assert!(matches!(tried, Err(DbError::Query(_))), "{tried:?}");
        db.close().await;
        assert!(matches!(db.read(|_| Ok(())).await, Err(DbError::Closed)));
        assert!(matches!(
            db.on_own_connection(|_| Ok(())).await,
            Err(DbError::Closed)
        ));
    }

    /// A panic inside a read poisons that slot's lock, which is recovered on
    /// the next read so all `READERS` slots keep working concurrently.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn panicked_reader_slot_is_recovered() {
        let (db, _folder) = temporary_db().await;
        let panicked = db
            .read(|_| -> rusqlite::Result<()> { panic!("boom inside read") })
            .await;
        assert!(
            matches!(panicked, Err(DbError::Interrupted)),
            "{panicked:?}"
        );

        let barrier = Arc::new(std::sync::Barrier::new(READERS));
        let mut reads = Vec::with_capacity(READERS);
        for _ in 0..READERS {
            let db = db.clone();
            let barrier = Arc::clone(&barrier);
            reads.push(tokio::spawn(async move {
                db.read(move |connection| {
                    barrier.wait();
                    connection.query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                        row.get::<_, i64>(0)
                    })
                })
                .await
            }));
        }
        for read in reads {
            assert!(read.await.unwrap().unwrap() > 0);
        }
    }

    /// `connect` configures `temp_store = MEMORY` so `on_own_connection` does
    /// not need a writable on-disk temp folder.
    #[tokio::test]
    async fn own_connection_uses_memory_temp_store() {
        let (db, _folder) = temporary_db().await;
        let temp_store: i64 = db
            .on_own_connection(|connection| {
                connection.query_row("PRAGMA temp_store", [], |row| row.get(0))
            })
            .await
            .unwrap();
        assert_eq!(temp_store, 2);
    }

    /// A backup's copy runs on its own connection while the writer is busy.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_copy_doesnt_wait_for_the_writer() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (db, folder) = temporary_db().await;
        // The writer holds its write until the copy is done (or 10 s pass,
        // so a copy that does wait can't hang the test). Order, not a clock:
        // a busy CI runner once took 1.16 s for the copy alone.
        let writing = Arc::new(AtomicBool::new(false));
        let copied = Arc::new(AtomicBool::new(false));
        let writer = db.clone();
        let slow_write = tokio::spawn({
            let (writing, copied) = (Arc::clone(&writing), Arc::clone(&copied));
            async move {
                writer
                    .call(move |connection| {
                        connection.execute(
                            "INSERT INTO settings (key, value) VALUES ('slow', 'x')",
                            [],
                        )?;
                        writing.store(true, Ordering::SeqCst);
                        let until = std::time::Instant::now() + Duration::from_secs(10);
                        while !copied.load(Ordering::SeqCst) && std::time::Instant::now() < until {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        Ok(copied.load(Ordering::SeqCst))
                    })
                    .await
            }
        });
        while !writing.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let into = folder.path().join("copy.db").to_string_lossy().into_owned();
        db.on_own_connection(move |connection| connection.execute("VACUUM INTO ?1", [&into]))
            .await
            .unwrap();
        copied.store(true, Ordering::SeqCst);
        assert!(folder.path().join("copy.db").exists());
        assert!(
            slow_write.await.unwrap().unwrap(),
            "the copy waited for the writer"
        );
    }

    /// Step 19 moves the Jellyfin and Plex links into one table: an
    /// upgrade keeps every link, and every account's way in.
    #[test]
    fn upgrading_keeps_jellyfin_and_plex_links() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        let before = MIGRATIONS
            .iter()
            .position(|migration| migration.version == 23)
            .ok_or("no migration 23")?;
        migrate_with(&mut connection, &MIGRATIONS[..before])?;
        connection.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at, rank)
                 VALUES (1, 'jo', 'jo', '!from-jellyfin', 'member', 10, 'user'),
                        (2, 'robin', 'robin', '!from-plex', 'member', 20, 'user'),
                        (3, 'sam', 'sam', 'hash', 'admin', 30, 'user');
             UPDATE accounts SET jellyfin_id = 'jf-abc' WHERE id = 1;
             UPDATE accounts SET plex_id = '101' WHERE id = 2;",
        )?;
        migrate(&mut connection)?;
        let links: Vec<(String, String, i64, i64)> = connection
            .prepare("SELECT service, subject, account_id, added_at FROM account_logins ORDER BY account_id")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(
            links,
            vec![
                ("jellyfin".to_string(), "jf-abc".to_string(), 1, 10),
                ("plex".to_string(), "101".to_string(), 2, 20),
            ]
        );
        // The old columns are gone; one person at a service, one account.
        assert!(
            connection
                .execute("UPDATE accounts SET plex_id = 'x'", [])
                .is_err()
        );
        assert!(
            connection
                .execute(
                    "INSERT INTO account_logins (service, subject, account_id, added_at)
                     VALUES ('plex', '101', 3, 40)",
                    [],
                )
                .is_err()
        );
        Ok(())
    }

    /// A change that leaves a broken link is undone and not marked as done,
    /// so Bottleship keeps refusing to start instead of refusing once and then
    /// running on the broken links.
    #[test]
    fn a_change_that_breaks_a_link_is_undone_every_time() -> Result<(), Box<dyn std::error::Error>>
    {
        const STEPS: &[Migration] = &[
            Migration {
                version: 1,
                name: "tables",
                sql: "CREATE TABLE parents (id INTEGER PRIMARY KEY);
                      CREATE TABLE children (
                          id INTEGER PRIMARY KEY,
                          parent INTEGER NOT NULL REFERENCES parents (id)
                      );",
            },
            Migration {
                version: 2,
                name: "breaks a link",
                sql: "INSERT INTO children (id, parent) VALUES (1, 42);",
            },
        ];
        let mut connection = Connection::open_in_memory()?;
        for attempt in 1..=2 {
            let result = migrate_with(&mut connection, STEPS);
            assert!(
                matches!(result, Err(DbError::BrokenLinks(1))),
                "attempt {attempt}: {result:?}"
            );
        }
        let applied: i64 =
            connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                row.get(0)
            })?;
        assert_eq!(applied, 1, "the breaking change is not marked as done");
        let children: i64 =
            connection.query_row("SELECT COUNT(*) FROM children", [], |row| row.get(0))?;
        assert_eq!(children, 0, "the breaking change was undone");
        // Links are checked again afterwards.
        let checking: i64 = connection.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
        assert_eq!(checking, 1);
        Ok(())
    }

    /// Website files uploaded before they moved to disk stay in the
    /// database, readable as before, with their size noted.
    #[test]
    fn files_uploaded_before_the_move_to_disk_are_kept() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        for migration in MIGRATIONS.iter().filter(|m| m.version < 15) {
            connection.execute_batch(migration.sql)?;
        }
        connection.execute_batch(
            "CREATE TABLE schema_migrations (
                 version INTEGER PRIMARY KEY NOT NULL, name TEXT NOT NULL,
                 applied_at TEXT NOT NULL DEFAULT 'then') STRICT;",
        )?;
        for migration in MIGRATIONS.iter().filter(|m| m.version < 15) {
            connection.execute(
                "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
                (migration.version, migration.name),
            )?;
        }
        connection.execute(
            "INSERT INTO site_blobs (hash, data) VALUES (x'01', CAST('hello' AS BLOB))",
            [],
        )?;
        migrate(&mut connection)?;
        let (size, data): (i64, Option<Vec<u8>>) = connection.query_row(
            "SELECT size, data FROM site_blobs WHERE hash = x'01'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(size, 5);
        assert_eq!(data.as_deref(), Some(&b"hello"[..]));
        Ok(())
    }

    /// #526: the alert places table is made again to allow Matrix; places
    /// that were there, and the per-monitor choices that point at them, stay.
    #[test]
    fn alert_places_survive_the_table_being_made_again_for_matrix()
    -> Result<(), Box<dyn std::error::Error>> {
        let version = MIGRATIONS
            .iter()
            .find(|m| m.name == "matrix_alerts")
            .map(|m| m.version)
            .ok_or("no matrix_alerts migration")?;
        let mut connection = Connection::open_in_memory()?;
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        for migration in MIGRATIONS.iter().filter(|m| m.version < version) {
            connection.execute_batch(migration.sql)?;
        }
        connection.execute_batch(
            "CREATE TABLE schema_migrations (
                 version INTEGER PRIMARY KEY NOT NULL, name TEXT NOT NULL,
                 applied_at TEXT NOT NULL DEFAULT 'then') STRICT;",
        )?;
        for migration in MIGRATIONS.iter().filter(|m| m.version < version) {
            connection.execute(
                "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
                (migration.version, migration.name),
            )?;
        }
        connection.execute_batch(
            "INSERT INTO alert_destinations (id, service, shown, sealed, kinds, made_at, last_problem)
                 VALUES (7, 'ntfy', 'http://ntfy.lan/home', x'0a0b', 'app_down', 5, 'answered 500');
             INSERT INTO monitors (address, name, seen_at) VALUES ('https://a.lan/', 'A', 0);
             INSERT INTO monitor_alert_places (address, destination_id) VALUES ('https://a.lan/', 7);",
        )?;
        migrate(&mut connection)?;
        let kept: (String, Vec<u8>, String, Option<String>) = connection.query_row(
            "SELECT shown, sealed, kinds, last_problem FROM alert_destinations WHERE id = 7",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        assert_eq!(
            kept,
            (
                "http://ntfy.lan/home".to_string(),
                vec![0x0a, 0x0b],
                "app_down".to_string(),
                Some("answered 500".to_string())
            )
        );
        let chosen: i64 = connection.query_row(
            "SELECT COUNT(*) FROM monitor_alert_places WHERE destination_id = 7",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(chosen, 1);
        // Matrix is now allowed; a made-up service still is not.
        connection.execute(
            "INSERT INTO alert_destinations (service, shown, sealed, made_at) VALUES ('matrix', 'x', x'', 1)",
            [],
        )?;
        assert!(connection
            .execute(
                "INSERT INTO alert_destinations (service, shown, sealed, made_at) VALUES ('pigeon', 'x', x'', 1)",
                [],
            )
            .is_err());
        let broken: i64 =
            connection.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })?;
        assert_eq!(broken, 0);
        Ok(())
    }

    /// Step 20: an invite used before invites could be used several times
    /// keeps its one use, whether or not the account it made still exists.
    #[test]
    fn invites_used_before_step_20_keep_their_one_use() -> Result<(), Box<dyn std::error::Error>> {
        let version = MIGRATIONS
            .iter()
            .find(|m| m.name == "invite_uses")
            .map(|m| m.version)
            .ok_or("no invite_uses migration")?;
        let mut connection = Connection::open_in_memory()?;
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        for migration in MIGRATIONS.iter().filter(|m| m.version < version) {
            connection.execute_batch(migration.sql)?;
        }
        connection.execute_batch(
            "CREATE TABLE schema_migrations (
                 version INTEGER PRIMARY KEY NOT NULL, name TEXT NOT NULL,
                 applied_at TEXT NOT NULL DEFAULT 'then') STRICT;",
        )?;
        for migration in MIGRATIONS.iter().filter(|m| m.version < version) {
            connection.execute(
                "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
                (migration.version, migration.name),
            )?;
        }
        connection.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at)
                 VALUES (1, 'Sam', 'sam', 'x', 'admin', 1),
                        (2, 'Robin', 'robin', 'x', 'member', 2);
             -- Used by Robin, who is still here.
             INSERT INTO invites (id, code_hash, made_by, made_at, expires_at, used_at, used_by)
                 VALUES (1, x'01', 1, 10, 99, 20, 2);
             -- Used by someone whose account was deleted since.
             INSERT INTO invites (id, code_hash, made_by, made_at, expires_at, used_at, used_by)
                 VALUES (2, x'02', 1, 10, 99, 30, NULL);
             -- Never used.
             INSERT INTO invites (id, code_hash, made_by, made_at, expires_at)
                 VALUES (3, x'03', 1, 10, 99);",
        )?;
        migrate(&mut connection)?;

        let uses: Vec<(i64, Option<i64>, String, i64)> = connection
            .prepare(
                "SELECT invite_id, account_id, username, used_at FROM invite_uses
                 ORDER BY invite_id",
            )?
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(
            uses,
            vec![
                (1, Some(2), "Robin".to_string(), 20),
                (2, None, String::new(), 30),
            ]
        );
        let most: Vec<i64> = connection
            .prepare("SELECT max_uses FROM invites ORDER BY id")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(most, vec![1, 1, 1]);
        let broken: i64 =
            connection.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })?;
        assert_eq!(broken, 0);
        Ok(())
    }

    /// Step 45e: rebuilding `tiles` for machine tiles keeps every tile, its
    /// groups, icon and widget, and the links between them still hold.
    #[test]
    fn tiles_made_before_machine_tiles_survive_the_rebuild()
    -> Result<(), Box<dyn std::error::Error>> {
        let version = MIGRATIONS
            .iter()
            .find(|m| m.name == "machine_tiles")
            .map(|m| m.version)
            .ok_or("no machine_tiles migration")?;
        let mut connection = Connection::open_in_memory()?;
        for migration in MIGRATIONS.iter().filter(|m| m.version < version) {
            connection.execute_batch(migration.sql)?;
        }
        connection.execute_batch(
            "CREATE TABLE schema_migrations (
                 version INTEGER PRIMARY KEY NOT NULL, name TEXT NOT NULL,
                 applied_at TEXT NOT NULL DEFAULT 'then') STRICT;",
        )?;
        for migration in MIGRATIONS.iter().filter(|m| m.version < version) {
            connection.execute(
                "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
                (migration.version, migration.name),
            )?;
        }
        connection.execute_batch(
            "INSERT INTO groups (id, name, name_key, created_at) VALUES (1, 'Family', 'family', 1);
             INSERT INTO dashboards (id, name, created_at) VALUES (1, 'Home', 1);
             INSERT INTO tiles (id, dashboard_id, position, kind, title, address, body, width,
                                height, visibility, min_rank, up, checked_at, icon)
                 VALUES (1, 1, 1, 'app', 'Jellyfin', 'http://media.lan', '', 2, 1, 'groups',
                         'user', 1, 50, 'ui:film'),
                        (2, 1, 2, 'note', 'Rules', '', 'Be kind.', 1, 2, 'same', 'user', NULL,
                         NULL, NULL),
                        (3, 1, 3, 'widget', 'Pi-hole', '', '', 1, 1, 'signed_in', 'power_user',
                         NULL, NULL, NULL);
             INSERT INTO tile_groups (tile_id, group_id) VALUES (1, 1);
             INSERT INTO widgets (tile_id, service, fetch_from) VALUES (3, 'pihole', 'http://pi.lan');
             INSERT INTO machines (id, name, made_at) VALUES ('machine01', 'Media server', 5);",
        )?;
        migrate(&mut connection)?;

        type Row = (
            i64,
            String,
            String,
            String,
            u8,
            u8,
            String,
            String,
            Option<bool>,
            Option<String>,
            Option<String>,
        );
        let tiles: Vec<Row> = connection
            .prepare(
                "SELECT id, kind, title, body, width, height, visibility, min_rank, up, icon,
                        machine_id
                   FROM tiles ORDER BY position",
            )?
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                    row.get(10)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let row = |id: i64,
                   kind: &str,
                   title: &str,
                   body: &str,
                   w: u8,
                   h: u8,
                   vis: &str,
                   rank: &str,
                   up: Option<bool>,
                   icon: Option<&str>| {
            (
                id,
                kind.to_string(),
                title.to_string(),
                body.to_string(),
                w,
                h,
                vis.to_string(),
                rank.to_string(),
                up,
                icon.map(str::to_string),
                None,
            )
        };
        assert_eq!(
            tiles,
            vec![
                row(
                    1,
                    "app",
                    "Jellyfin",
                    "",
                    2,
                    1,
                    "groups",
                    "user",
                    Some(true),
                    Some("ui:film")
                ),
                row(
                    2, "note", "Rules", "Be kind.", 1, 2, "same", "user", None, None
                ),
                row(
                    3,
                    "widget",
                    "Pi-hole",
                    "",
                    1,
                    1,
                    "signed_in",
                    "power_user",
                    None,
                    None
                ),
            ]
        );
        let broken: i64 =
            connection.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })?;
        assert_eq!(broken, 0);
        let kept: (i64, i64) = connection.query_row(
            "SELECT (SELECT COUNT(*) FROM tile_groups WHERE tile_id = 1 AND group_id = 1),
                    (SELECT COUNT(*) FROM widgets WHERE tile_id = 3 AND service = 'pihole')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(kept, (1, 1), "the tile's group and widget are kept");
        // An older machine has no maker on record.
        let made_by: Option<i64> =
            connection.query_row("SELECT made_by FROM machines", [], |row| row.get(0))?;
        assert_eq!(made_by, None);

        // The new kind is taken, and the links still work both ways.
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        connection.execute(
            "INSERT INTO tiles (id, dashboard_id, kind, title, machine_id)
                 VALUES (4, 1, 'machine', 'Server', 'machine01')",
            [],
        )?;
        connection.execute("DELETE FROM machines WHERE id = 'machine01'", [])?;
        let machine: Option<String> =
            connection.query_row("SELECT machine_id FROM tiles WHERE id = 4", [], |row| {
                row.get(0)
            })?;
        assert_eq!(machine, None, "a removed machine leaves its tile");
        connection.execute("DELETE FROM dashboards WHERE id = 1", [])?;
        let left: i64 = connection.query_row(
            "SELECT (SELECT COUNT(*) FROM tiles) + (SELECT COUNT(*) FROM widgets)
                  + (SELECT COUNT(*) FROM tile_groups)",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(
            left, 0,
            "tiles, widgets and tile groups go with their dashboard"
        );
        Ok(())
    }

    #[test]
    fn the_old_theme_setting_moves_into_the_live_look() -> Result<(), Box<dyn std::error::Error>> {
        for (old, expected) in [
            (Some("midnight"), "midnight"),
            (Some("paper"), "standard"),
            (Some("high_contrast"), "standard"),
            (Some(""), "standard"),
            (Some("neon"), "standard"),
            (None, "standard"),
        ] {
            let mut connection = Connection::open_in_memory()?;
            connection.execute_batch(
                "CREATE TABLE schema_migrations (
                     version INTEGER PRIMARY KEY NOT NULL, name TEXT NOT NULL,
                     applied_at TEXT NOT NULL DEFAULT 'then') STRICT;",
            )?;
            for migration in MIGRATIONS.iter().filter(|m| m.version < 28) {
                connection.execute_batch(migration.sql)?;
                connection.execute(
                    "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
                    (migration.version, migration.name),
                )?;
            }
            if let Some(old) = old {
                connection.execute(
                    "INSERT INTO settings (key, value) VALUES ('theme', ?1)",
                    [old],
                )?;
            }
            migrate(&mut connection)?;
            let theme: String =
                connection.query_row("SELECT theme FROM site_looks WHERE id = 1", [], |row| {
                    row.get(0)
                })?;
            assert_eq!(theme, expected, "{old:?}");
            let left: i64 = connection.query_row(
                "SELECT COUNT(*) FROM settings WHERE key = 'theme'",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(left, 0);
        }
        Ok(())
    }

    #[test]
    fn a_look_cannot_hold_css_or_made_up_choices() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        migrate(&mut connection)?;
        let try_accent = |accent: &str| {
            connection.execute("UPDATE site_looks SET accent = ?1 WHERE id = 1", [accent])
        };
        assert!(try_accent("#0a1b2c").is_ok());
        for bad in ["#0A1B2C", "red", "#fff", "#123456;}", "#12345g", ""] {
            assert!(try_accent(bad).is_err(), "{bad}");
        }
        assert!(
            connection
                .execute("UPDATE site_looks SET font = 'comic' WHERE id = 1", [])
                .is_err()
        );
        assert!(
            connection
                .execute("UPDATE site_looks SET corners = 'pointy' WHERE id = 1", [])
                .is_err()
        );
        assert!(
            connection
                .execute(
                    "INSERT INTO site_looks (id, theme, version) VALUES (3, 'x', 1)",
                    []
                )
                .is_err()
        );
        assert!(
            connection
                .execute(
                    "UPDATE site_looks SET background_type = 'image/svg+xml' WHERE id = 1",
                    []
                )
                .is_err()
        );
        Ok(())
    }

    const TWO: &[Migration] = &[
        Migration {
            version: 1,
            name: "one",
            sql: "CREATE TABLE one (id INTEGER PRIMARY KEY);",
        },
        Migration {
            version: 2,
            name: "two",
            sql: "CREATE TABLE two (id INTEGER PRIMARY KEY);",
        },
        Migration {
            version: 3,
            name: "three",
            sql: "CREATE TABLE three (id INTEGER PRIMARY KEY);",
        },
    ];

    /// A database that got change 3 before change 2 (a branch with a higher
    /// number ran first) still gets change 2, and 1 and 3 aren't run again
    /// (#325).
    #[test]
    fn a_skipped_lower_change_is_applied() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        migrate_with(&mut connection, &[TWO[0], TWO[2]])?;
        assert!(connection.prepare("SELECT id FROM two").is_err());

        migrate_with(&mut connection, TWO)?;
        connection.prepare("SELECT id FROM two")?;
        let versions: Vec<i64> = connection
            .prepare("SELECT version FROM schema_migrations ORDER BY version")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        assert_eq!(versions, [1, 2, 3]);
        let links: i64 = connection.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
        assert_eq!(links, 1);

        // Running again changes nothing (a second CREATE TABLE would fail).
        migrate_with(&mut connection, TWO)?;
        Ok(())
    }

    /// The same number under another name came from another build: refused,
    /// with nothing changed.
    #[test]
    fn a_change_from_another_build_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        migrate_with(&mut connection, &TWO[..1])?;
        connection.execute(
            "INSERT INTO schema_migrations (version, name) VALUES (2, 'branch two')",
            [],
        )?;

        let result = migrate_with(&mut connection, TWO);
        assert!(
            matches!(
                &result,
                Err(DbError::OtherBuildDatabase { version: 2, found, expected: "two" })
                    if found == "branch two"
            ),
            "{result:?}"
        );
        assert!(connection.prepare("SELECT id FROM three").is_err());
        Ok(())
    }

    #[test]
    fn a_database_from_a_newer_bottleship_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        migrate(&mut connection)?;
        connection.execute(
            "INSERT INTO schema_migrations (version, name) VALUES (9999, 'from the future')",
            [],
        )?;

        let result = migrate(&mut connection);
        assert!(matches!(
            result,
            Err(DbError::NewerDatabase { found: 9999, .. })
        ));
        Ok(())
    }

    #[test]
    fn an_old_homepage_is_dropped_cleanly() -> Result<(), Box<dyn std::error::Error>> {
        use rusqlite::OptionalExtension;
        // A database as Bottleship left it before migration 11, with a homepage.
        let mut connection = Connection::open_in_memory()?;
        connection.execute_batch(
            "CREATE TABLE schema_migrations (
                 version INTEGER PRIMARY KEY NOT NULL, name TEXT NOT NULL,
                 applied_at TEXT NOT NULL DEFAULT 'then') STRICT;",
        )?;
        for migration in MIGRATIONS.iter().filter(|m| m.version < 11) {
            connection.execute_batch(migration.sql)?;
            connection.execute(
                "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
                (migration.version, migration.name),
            )?;
        }
        connection.execute_batch(
            "INSERT INTO settings (key, value) VALUES
                 ('homepage', 'page:1'), ('landing_users', 'homepage'),
                 ('landing_admins', 'dashboard:3');
             INSERT INTO pages (title, slug, body, layout, position, created_at, updated_at)
                 VALUES ('Welcome', 'welcome', 'Hi', 'homepage', 1, 0, 0);",
        )?;

        migrate(&mut connection)?;

        let value = |key: &str| -> rusqlite::Result<Option<String>> {
            connection
                .query_row(
                    "SELECT value FROM settings WHERE key = ?1
                     UNION ALL
                     SELECT value FROM hub_site_settings WHERE key = ?1 AND hub_site_id = 1",
                    [key],
                    |row| row.get(0),
                )
                .optional()
        };
        assert_eq!(value("homepage")?, None);
        // Step 24 (migration 28) moved the landing choices to `home_*`: a
        // dashboard stays, anything else becomes Bottleship Home.
        assert_eq!(value("landing_users")?, None);
        assert_eq!(value("landing_admins")?, None);
        assert_eq!(value("home_users")?.as_deref(), Some("builtin"));
        assert_eq!(value("home_admins")?.as_deref(), Some("dashboard:3"));
        assert_eq!(value("home_visitors")?.as_deref(), Some("signin"));
        assert_eq!(value("home_power_users")?.as_deref(), Some("builtin"));
        assert_eq!(value("sign_in_message")?.as_deref(), Some(""));
        let layout: String = connection.query_row(
            "SELECT layout FROM pages WHERE slug = 'welcome'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(layout, "plain");
        Ok(())
    }

    #[test]
    fn rebuilding_the_tiles_table_keeps_tiles_and_their_groups()
    -> Result<(), Box<dyn std::error::Error>> {
        // A database as Bottleship left it before migration 12, with a tile
        // limited to a group.
        let mut connection = Connection::open_in_memory()?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.execute_batch(
            "CREATE TABLE schema_migrations (
                 version INTEGER PRIMARY KEY NOT NULL, name TEXT NOT NULL,
                 applied_at TEXT NOT NULL DEFAULT 'then') STRICT;",
        )?;
        for migration in MIGRATIONS.iter().filter(|m| m.version < 12) {
            connection.execute_batch(migration.sql)?;
            connection.execute(
                "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
                (migration.version, migration.name),
            )?;
        }
        connection.execute_batch(
            "INSERT INTO groups (id, name, name_key, created_at) VALUES (5, 'Family', 'family', 0);
             INSERT INTO dashboards (id, name, created_at) VALUES (1, 'Home', 0);
             INSERT INTO tiles (id, dashboard_id, kind, title, visibility)
                 VALUES (9, 1, 'note', 'Hello', 'groups');
             INSERT INTO tile_groups (tile_id, group_id) VALUES (9, 5);",
        )?;

        migrate(&mut connection)?;

        let groups: i64 = connection.query_row(
            "SELECT COUNT(*) FROM tile_groups WHERE tile_id = 9",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(groups, 1);
        connection.execute(
            "INSERT INTO tiles (dashboard_id, kind, title) VALUES (1, 'widget', 'Pi-hole')",
            [],
        )?;
        // Foreign keys are back on: a tile on a missing dashboard is refused.
        assert!(
            connection
                .execute(
                    "INSERT INTO tiles (dashboard_id, kind, title) VALUES (99, 'note', 'x')",
                    [],
                )
                .is_err()
        );
        // And deleting a tile still takes its group rows with it.
        connection.execute("DELETE FROM tiles WHERE id = 9", [])?;
        let left: i64 =
            connection.query_row("SELECT COUNT(*) FROM tile_groups", [], |row| row.get(0))?;
        assert_eq!(left, 0);
        Ok(())
    }

    /// Tables that belong to the whole hub, not to one site: accounts and
    /// sign-in, the Server and System pages, and the shared stores. Every
    /// other table must carry `hub_site_id` or point (through a foreign key)
    /// at a table that does, so a site's things can't leak into another
    /// site's. Adding a table means deciding which it is.
    const HUB_WIDE_TABLES: &[&str] = &[
        // Admins who put the "Pair a host" card away (stage 3).
        "ghostship_card_hidden",
        // Integrations an admin made on the "Make your own" form.
        "custom_integrations",
        "mastodon_poster",
        // The welcome guide new members see after an invite (from Wizarr).
        "caddy_found",
        "found_hidden",
        "caddyfile_backups",
        "account_logins",
        "accounts",
        "backup_runs",
        // The emails about new sign-ins that wait to be sent (0.0.6).
        "sign_in_mail",
        // Each person's own menu, like the account it belongs to (#324).
        "account_menu",
        // How each person likes the network map drawn (#591).
        "account_map_layout",
        // Each person's notifications, like the account they belong to (#323).
        "notifications",
        // Reports to the admins (#468) belong to a person, not a site.
        "reports",
        "report_replies",
        // One marker for the whole install: the outside-files upgrade ran (#464).
        "outside_upgrade",
        "activity",
        "admin_alerts",
        "admin_sign_in_places",
        "alert_destinations",
        "alerts_sent",
        "backup_settings",
        "capability_grants",
        "cloudflare",
        "cloudflare_names",
        "cloudflare_records",
        "cloudflare_zones",
        "collection_edit_groups",
        "collection_fields",
        "collection_row_versions",
        "collection_rows",
        "collection_view_groups",
        "collections",
        "contact_counts",
        "edge_events",
        "email_links",
        "event_outbox",
        "ghostship_updates",
        "group_members",
        "groups",
        "heartbeats",
        "host_watch_known",
        "host_watch_state",
        "hub_sites",
        "icons",
        "integration_switches",
        "invite_emails",
        "invite_groups",
        "invite_uses",
        "invites",
        "jellyfin_settings",
        "join_agreements",
        "join_rules",
        "join_sets",
        "login_failures",
        "login_providers",
        "login_waits",
        "machine_codes",
        "machine_conditions",
        "machine_inventory",
        "machine_limits",
        // Limits from an import, for hosts still to be added.
        "waiting_limits",
        // When alerts are held back, and which were.
        "quiet_hours",
        "held_alerts",
        "machine_lldp",
        "machine_vms",
        // Each sweep's run (Scanopy port, P3 Scan).
        "scan_runs",
        // Which switch port each device is on, from a machine (S2).
        "switch_macs",
        "switch_problems",
        // How fast each switch port runs, and when a host's news was last
        // told (0.0.6).
        "switch_speeds",
        "machine_told",
        "machine_stats",
        "machine_stats_daily",
        "machine_stats_hours",
        "container_alert_hits",
        "container_alert_hour",
        "container_alert_rules",
        "container_hours",
        "container_minutes",
        "container_days",
        "machine_units",
        // A name and an archive mark for a host's drive (Hosts > Drives).
        "machine_drive_notes",
        // A drive's SMART attributes, an hour apart (Hosts > Drives).
        "machine_drive_attributes",
        // An admin's own limits for a drive's SMART readings (#593).
        "machine_drive_limits",
        // A machine's updates, update window and its queue (C2), its stacks,
        // their notes and Git sources (C3, C4) and its scheduled jobs (C4):
        // machines belong to the whole hub, like the tables above.
        "container_updates",
        "queued_updates",
        "update_windows",
        "machine_stacks",
        "stack_notes",
        "stack_git",
        "container_jobs",
        "update_held_back",
        "machines",
        "mail_settings",
        "maintenance",
        // Which places hear a monitor (U3).
        "monitor_alert_places",
        "monitors",
        "network_apps",
        "network_devices",
        "network_diagram",
        "network_events",
        "network_layouts",
        "network_links",
        "network_moments",
        "network_ports",
        "network_samples",
        "network_seen",
        "network_settings",
        "network_shares",
        "network_sources",
        "network_tag_members",
        "network_tags",
        "network_uplinks",
        "number_alert_hour",
        "passkey_ceremonies",
        "passkeys",
        "pending_logins",
        "plex_pins",
        "plex_settings",
        "plugin_files",
        "plugin_log",
        "plugin_uploads",
        "plugins",
        "port_checks",
        "recovery_codes",
        "scrape_tokens",
        "search_engines",
        "second_steps",
        "security_alert_counts",
        "security_alerts",
        "security_mutes",
        "security_settings",
        "sessions",
        "settings",
        "site_blobs",
        "start_pages",
        "suricata_health",
        "theme_packages",
        // Full themes got from the signed list (0.0.6): every site may pick one.
        "downloaded_themes",
        "downloaded_theme_files",
        "uptime_checks",
        "uptime_days",
        "visits_daily",
        "visits_details",
        "visits_unique",
        "network_racks",
        "network_rack_mounts",
        "collection_notices",
        // What each person said OK to in the privacy notice (job 8).
        "privacy_acks",
        "privacy_choices",
        "member_places",
        "map_places",
        "privacy_app_marks",
        // Reports by email (#518 task 4).
        "report_outbox",
        "report_member_email",
        // Reports sent to Forgejo (#518 task 5).
        "report_forge",
        "report_issues",
        // Pictures sent with a report (#518 task 6).
        "report_images",
        "visit_links",
        "visit_link_days",
        "visit_funnels",
        "web_checks",
        // Status checks are the hub's, like web_checks: their groups, tags and
        // maintenance times (#521).
        "check_groups",
        "check_tags",
        "check_group_members",
        "check_tag_members",
        "check_maintenance",
        "check_maintenance_targets",
        // When each checked address's certificate runs out (Status, 0.0.5):
        // keyed by the address, as monitors are.
        "check_certificates",
        // Deleted checks of the hub's, by their address.
        "removed_checks",
        // The badges of the hub's checks, keyed by their address.
        "check_badges",
        // A heartbeat's pings, kept with the heartbeat they belong to, and
        // heartbeats are the hub's (listed above), as monitors are.
        "heartbeat_pings",
        // And its history by day, the same.
        "heartbeat_days",
    ];

    #[test]
    fn every_site_level_table_belongs_to_a_hub_site() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        migrate(&mut connection)?;
        let tables: Vec<String> = connection
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table'
                   AND name NOT LIKE 'sqlite_%' AND name != 'schema_migrations'",
            )?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut owned: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for table in &tables {
            let has_column: bool = connection.query_row(
                "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = 'hub_site_id')",
                [table],
                |row| row.get(0),
            )?;
            if has_column {
                owned.insert(table.clone());
            }
        }
        // Follow foreign keys until nothing new is found.
        loop {
            let mut added = false;
            for table in &tables {
                if owned.contains(table) {
                    continue;
                }
                let parents: Vec<String> = connection
                    .prepare("SELECT \"table\" FROM pragma_foreign_key_list(?1)")?
                    .query_map([table], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                if parents.iter().any(|parent| owned.contains(parent)) {
                    owned.insert(table.clone());
                    added = true;
                }
            }
            if !added {
                break;
            }
        }
        for table in &tables {
            let wide = HUB_WIDE_TABLES.contains(&table.as_str());
            assert!(
                owned.contains(table) || wide,
                "`{table}` has no hub_site_id and no foreign key to a table that has one: \
                 add the column, or list it in HUB_WIDE_TABLES if it is shared by every site"
            );
            assert!(
                !(owned.contains(table) && wide),
                "`{table}` is listed as hub-wide but belongs to a site"
            );
        }
        for name in HUB_WIDE_TABLES {
            assert!(
                tables.iter().any(|table| table == name),
                "HUB_WIDE_TABLES lists `{name}`, which no longer exists"
            );
        }
        Ok(())
    }

    #[test]
    fn an_existing_site_becomes_the_main_hub_site() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        migrate_to(&mut connection, 77)?;
        connection.execute_batch(
            "INSERT OR REPLACE INTO settings (key, value) VALUES
                 ('site_name', 'My lab'), ('caddy_domain', 'lab.example.com'),
                 ('tagline', 'Hello'), ('home_welcome', 'Hi'), ('time_zone', 'Europe/Berlin'),
                 ('logo_version', '4');
             INSERT INTO pages (title, slug, body, position, created_at, updated_at)
                 VALUES ('Help', 'help', 'x', 1, 0, 0);
             INSERT OR REPLACE INTO site_logo (id, content_type, data, version)
                 VALUES (1, 'image/png', x'00', 4);
             INSERT OR REPLACE INTO site_looks (id, theme, version) VALUES (1, 'paper', 2), (2, 'standard', 1);
             INSERT INTO home_versions (number, uploaded_at, file_name, file_count, total_bytes)
                 VALUES (1, 0, 'a.zip', 1, 1);
             UPDATE home_live SET version_id = 1;
             INSERT INTO dashboards (name, created_at) VALUES ('Lab', 0);
             INSERT INTO sidebar_items (kind, target, position) VALUES ('page', 1, 1);
             INSERT INTO redirects (from_path, to_target, permanent, made_at) VALUES ('/a', '/b', 1, 0);
             INSERT INTO groups (id, name, name_key, created_at) VALUES (1, 'Family', 'family', 0);
             INSERT INTO page_groups (page_id, group_id) VALUES (1, 1);
             INSERT INTO page_pictures (page_id, name, content_type, data, created_at)
                 VALUES (1, 'a.png', 'image/png', x'00', 0);
             INSERT INTO contact_messages (page_id, page_title, body, received_at)
                 VALUES (1, 'Help', 'Hello', 0);
             INSERT INTO site_blobs (hash, size, data) VALUES (x'01', 1, x'00');
             INSERT INTO home_files (version_id, path, hash) VALUES (1, 'index.html', x'01');
             INSERT INTO sites (address, created_at) VALUES ('blog.example.com', 0);
             INSERT INTO apps (name, address, created_at) VALUES ('TV', 'tv.example.com', 0);
             INSERT INTO announcements (message, kind, visibility, starts_at, ends_at, made_at)
                 VALUES ('Hi', 'information', 'everyone', 0, 1, 0);",
        )?;
        migrate(&mut connection)?;

        // Children keep their links.
        for (table, wanted) in [
            ("page_groups WHERE page_id = 1 AND group_id = 1", 1),
            ("page_pictures WHERE page_id = 1", 1),
            ("contact_messages WHERE page_id = 1 AND hub_site_id = 1", 1),
            ("home_files WHERE version_id = 1 AND path = 'index.html'", 1),
            // The moved keys are gone from `settings`.
            (
                "settings WHERE key IN ('site_name', 'tagline', 'home_welcome', 'logo_version')",
                0,
            ),
        ] {
            let found: i64 =
                connection.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })?;
            assert_eq!(found, wanted, "{table}");
        }

        let (name, domain): (String, String) = connection.query_row(
            "SELECT name, domain FROM hub_sites WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(
            (name.as_str(), domain.as_str()),
            ("My lab", "lab.example.com")
        );
        let site_value = |key: &str| -> rusqlite::Result<Option<String>> {
            use rusqlite::OptionalExtension;
            connection
                .query_row(
                    "SELECT value FROM hub_site_settings WHERE hub_site_id = 1 AND key = ?1",
                    [key],
                    |row| row.get(0),
                )
                .optional()
        };
        assert_eq!(site_value("tagline")?.as_deref(), Some("Hello"));
        assert_eq!(site_value("home_welcome")?.as_deref(), Some("Hi"));
        assert_eq!(site_value("logo_version")?.as_deref(), Some("4"));
        // The time zone stays with the hub.
        let kept: i64 = connection.query_row(
            "SELECT COUNT(*) FROM settings WHERE key = 'time_zone'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(kept, 1);
        for table in [
            "pages",
            "dashboards",
            "sidebar_items",
            "redirects",
            "home_versions",
            "site_looks",
            "sites",
            "apps",
            "announcements",
            "contact_messages",
        ] {
            let off_main: i64 = connection.query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE hub_site_id != 1"),
                [],
                |row| row.get(0),
            )?;
            assert_eq!(off_main, 0, "{table}");
        }
        let looks: i64 =
            connection.query_row("SELECT COUNT(*) FROM site_looks", [], |row| row.get(0))?;
        assert_eq!(looks, 2);
        let logo: i64 = connection.query_row(
            "SELECT version FROM site_logo WHERE hub_site_id = 1",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(logo, 4);
        let live: Option<i64> =
            connection.query_row("SELECT version_id FROM home_live", [], |row| row.get(0))?;
        assert_eq!(live, Some(1));

        // The same page address works on a second site, but not twice on one.
        connection
            .execute_batch("INSERT INTO hub_sites (id, name, created) VALUES (2, 'Second', 0);")?;
        connection.execute(
            "INSERT INTO pages (hub_site_id, title, slug, body, position, created_at, updated_at)
             VALUES (2, 'Help', 'help', 'x', 1, 0, 0)",
            [],
        )?;
        assert!(
            connection
                .execute(
                    "INSERT INTO pages (title, slug, body, position, created_at, updated_at)
                     VALUES ('Help again', 'help', 'x', 2, 0, 0)",
                    [],
                )
                .is_err()
        );
        // Deleting a page still undoes a Home choice that pointed at it, and
        // its menu entry.
        connection.execute(
            "UPDATE hub_site_settings SET value = 'page:1' WHERE key = 'home_users'",
            [],
        )?;
        connection.execute("DELETE FROM pages WHERE id = 1", [])?;
        assert_eq!(site_value("home_users")?.as_deref(), Some("builtin"));
        let menu: i64 =
            connection.query_row("SELECT COUNT(*) FROM sidebar_items", [], |row| row.get(0))?;
        assert_eq!(menu, 0);
        // The other Home-choice triggers (dashboard, website, app) work too.
        for (kind, table) in [
            ("dashboard", "dashboards"),
            ("site", "sites"),
            ("app", "apps"),
        ] {
            let id: i64 =
                connection.query_row(&format!("SELECT id FROM {table} LIMIT 1"), [], |row| {
                    row.get(0)
                })?;
            connection.execute(
                "UPDATE hub_site_settings SET value = ?1 WHERE key = 'home_admins'",
                [format!("{kind}:{id}")],
            )?;
            connection.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [id])?;
            assert_eq!(
                site_value("home_admins")?.as_deref(),
                Some("builtin"),
                "{kind}"
            );
        }
        // The main site follows the Caddy domain and the site name.
        connection.execute(
            "UPDATE settings SET value = 'new.example.com' WHERE key = 'caddy_domain'",
            [],
        )?;
        connection.execute(
            "UPDATE hub_site_settings SET value = 'Renamed' WHERE key = 'site_name'",
            [],
        )?;
        let (name, domain): (String, String) = connection.query_row(
            "SELECT name, domain FROM hub_sites WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(
            (name.as_str(), domain.as_str()),
            ("Renamed", "new.example.com")
        );
        let main = |connection: &Connection| -> rusqlite::Result<(String, String)> {
            connection.query_row(
                "SELECT name, domain FROM hub_sites WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        };
        // An empty or over-long name is shown as "Bottleship", and so stored.
        connection.execute(
            "UPDATE hub_site_settings SET value = '  ' WHERE key = 'site_name'",
            [],
        )?;
        assert_eq!(main(&connection)?.0, "Bottleship");
        connection.execute(
            "UPDATE hub_site_settings SET value = 'Back' WHERE key = 'site_name'",
            [],
        )?;
        connection.execute(
            "UPDATE hub_site_settings SET value = ?1 WHERE key = 'site_name'",
            ["x".repeat(61)],
        )?;
        assert_eq!(main(&connection)?.0, "Bottleship");
        connection.execute(
            "UPDATE hub_site_settings SET value = 'Back' WHERE key = 'site_name'",
            [],
        )?;
        assert_eq!(main(&connection)?.0, "Back");
        connection.execute("DELETE FROM hub_site_settings WHERE key = 'site_name'", [])?;
        assert_eq!(main(&connection)?.0, "Bottleship");
        // The domain follows the Caddy domain being removed and set again.
        connection.execute("DELETE FROM settings WHERE key = 'caddy_domain'", [])?;
        assert_eq!(main(&connection)?.1, "");
        connection.execute(
            "INSERT INTO settings (key, value) VALUES ('caddy_domain', 'again.example.com')",
            [],
        )?;
        assert_eq!(main(&connection)?.1, "again.example.com");
        Ok(())
    }

    /// Groups inside groups: every group keeps its number, name and
    /// place and its checks, at the top; after it a name is new only among
    /// the groups beside it.
    #[test]
    fn groups_carry_over_to_the_top_and_keep_their_checks() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut connection = Connection::open_in_memory()?;
        // Found by name, so that a change of number at a merge costs nothing here.
        let own = MIGRATIONS
            .iter()
            .find(|migration| migration.name == "check_group_parents")
            .ok_or("the migration is listed")?;
        migrate_to(&mut connection, own.version - 1)?;
        connection.execute_batch(
            "INSERT INTO check_groups (id, name, position) VALUES (3, 'Media', 1), (7, 'House', 0);
             INSERT INTO check_group_members (address, group_id) VALUES
                 ('https://a.lan/', 3), ('https://b.lan/', 7);",
        )?;
        migrate(&mut connection)?;
        let groups: Vec<(i64, String, i64, Option<i64>)> = connection
            .prepare("SELECT id, name, position, parent_id FROM check_groups ORDER BY id")?
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<Result<_, _>>()?;
        assert_eq!(
            groups,
            [
                (3, "Media".to_string(), 1, None),
                (7, "House".to_string(), 0, None)
            ]
        );
        let members: i64 = connection.query_row(
            "SELECT count(*) FROM check_group_members m JOIN check_groups g ON g.id = m.group_id",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(members, 2);
        let add = |name: &str, parent: Option<i64>| {
            connection.execute(
                "INSERT INTO check_groups (name, parent_id) VALUES (?1, ?2)",
                (name, parent),
            )
        };
        assert!(add("media", None).is_err(), "taken at the top");
        add("Media", Some(7))?;
        add("Media", Some(3))?;
        assert!(add("MEDIA", Some(7)).is_err(), "taken beside it");
        Ok(())
    }
}
