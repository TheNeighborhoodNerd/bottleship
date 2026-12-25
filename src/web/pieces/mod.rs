//! Shared pieces every section draws with (five-item menu, 2026-12-17):
//! Hosts, Containers, Network, Status and Settings use these, so the
//! sections look and behave as one product. Each piece is plain HTML that
//! works without a script, marks the current or chosen item in words and
//! shape as well as colour, and takes its colours from the theme's tokens
//! (`--done`, `--important`, `--problem`, `--accent`, `--hairline`).
//! Notes for the people building sections: `docs/UI-PIECES.md`.

pub mod chart;
pub mod chips;
pub mod list;
pub mod tabs;
pub mod words;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
