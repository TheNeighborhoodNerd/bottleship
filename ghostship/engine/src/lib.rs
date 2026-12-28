//! Ghostship's container engine: everything that reads or changes the
//! machine's containers, through the Docker or Podman API (`bollard`) and,
//! for quadlets, systemd over D-Bus (`zbus`). Plain functions that take an
//! engine connection and return `ghostship_proto` types, so Ghostship (and
//! its tests) import them as a library.
//!
//! This crate never reads Ghostship's settings, allow words or the link to
//! Bottleship: Ghostship checks what is allowed before it calls in here.
pub mod app_files;
pub mod changes;
pub mod compose;
pub mod containers;
pub mod create;
pub mod custom_templates;
pub mod edit;
pub mod edit_rules;
pub mod engine_info;
pub mod events;
pub mod files;
pub mod images;
pub mod import_files;
pub mod inspect;
pub mod libpod;
pub mod logs;
pub mod logwatch;
mod made_whole;
pub mod own_data;
pub mod pods;
pub mod processes;
pub mod progress;
pub mod raw_inspect;
pub mod reveal;
pub mod stacks;
pub mod stacks_deploy;
pub mod stacks_write;
pub mod still;
pub mod storage;
pub mod storage_create;
pub mod systemd;
pub mod taken;
pub mod terminal;
pub mod trouble;
pub mod unreported;
pub mod update;
pub mod usage;
