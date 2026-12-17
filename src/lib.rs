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
pub mod theme;
pub mod tokens;
pub mod updates;
pub mod upload_db;
pub mod uptime;
pub mod visits;
pub mod web;
pub mod welcome;
pub mod welcome_rules;
pub mod whats_new;
pub mod widgets;
