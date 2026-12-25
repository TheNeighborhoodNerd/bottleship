//! What the Import page reads besides apps and status checks (2026-12-14):
//! the alerts of Dozzle, the device names of Scanopy and the stacks of
//! Portainer. Only read here, in memory; the pages show what was found, and
//! nothing is saved until the admin says so.

pub mod dozzle;
pub mod from_host;
pub mod portainer;
pub mod scanopy;
mod tar;
pub mod words;

/// The first document of an uploaded YAML file, after the same checks as
/// every other import (aliases, depth and length).
fn yaml(text: &str) -> Result<yaml_rust2::Yaml, crate::homepage::Refused> {
    crate::homepage::prescan(text)?;
    yaml_rust2::YamlLoader::load_from_str(text)
        .ok()
        .and_then(|documents| documents.into_iter().next())
        .ok_or(crate::homepage::Refused::NotYaml)
}
