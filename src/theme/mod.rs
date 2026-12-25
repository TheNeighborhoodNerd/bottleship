//! Themes and the owner's look (roadmap step 24, `s32`).
//!
//! A theme is a set of colours, a font and a corner shape, written as a
//! `theme.json` ([`manifest`]). The built-in themes are `themes/<key>/theme.json`
//! in the repository ([`builtin`]); an admin may add more as zipped packages
//! ([`package`]). On top of the theme, the owner may choose an accent colour, a
//! font, the corners and a background picture ([`look`]), and every colour that
//! reaches a page is checked for readable contrast ([`contrast`]).
//!
//! Nothing a package or a form holds ever reaches the stylesheet as free text:
//! colours must be exactly `#rrggbb` in lower case, and every other choice is
//! one of a fixed list.

pub mod ai;
pub mod app_colours;
pub mod board;
pub mod builtin;
pub mod contrast;
pub mod downloaded;
pub mod downloads;
pub mod fonts;
pub mod globe;
pub mod look;
pub mod manifest;
pub mod moon;
pub mod package;
pub mod previews;
pub mod scene;
pub mod scene_package;
pub mod template;
pub mod top_bar;
