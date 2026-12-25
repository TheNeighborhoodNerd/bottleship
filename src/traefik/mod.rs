//! Traefik, driven by Bottleship (0.0.6): it writes one settings file of its
//! own for Traefik's file provider, asks Traefik's API whether it was taken,
//! and puts the old one back if not. The owner's labels, start settings and
//! other files are only ever read, through the API.
//!
//! Three things measured on 3.3.7 and 3.8.3 (2026-12-23) shape this:
//!
//! - A file Traefik can't read is ignored while it runs, but when it
//!   *starts* with one it loads no file of that folder at all, the owner's
//!   included. So the text is built from data, read back before it is
//!   written, and never left behind untested ([`apply`]).
//! - Another router for an app's name can win over Bottleship's and leave the
//!   app open, by a longer rule or on another entry point. So Bottleship's are
//!   on every entry point with the highest priority there is, and another
//!   router that names an app is refused ([`api::rivals`]).
//! - When the check at Bottleship can't be reached Traefik answers 500, and
//!   404 when a middleware is missing: both leave the app shut.
//!
//! Only Traefik 3, and only with its API: without it nothing could be checked.

pub mod api;
pub mod apply;
pub mod from_server;
pub mod how_run;
pub mod own_api;
pub mod settings;
pub mod watch;
pub mod without;
pub mod words;

pub use apply::{Look, Outcome, Reach, Removal, Traefik};
pub use without::Without;
