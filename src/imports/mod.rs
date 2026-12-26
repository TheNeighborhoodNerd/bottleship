//! What the Import page reads besides apps and status checks (2026-12-14):
//! the setup of Beszel, the alerts of Dozzle, the device names of Scanopy, the map of Homelable,
//! the stacks of Portainer and the addresses of Traefik. Only read here, in memory; the pages show what was found, and
//! nothing is saved until the admin says so.

pub mod beszel;
pub mod beszel_save;
pub mod dozzle;
pub mod from_host;
pub mod from_known;
pub mod homelable;
pub mod known_words;
pub mod portainer;
pub mod scanopy;
mod tar;
pub mod traefik;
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
