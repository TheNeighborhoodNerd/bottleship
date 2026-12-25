//! The API of a Traefik that hadn't turned it on, for the setup script: on
//! Traefik's own entry point, which is not published, and behind a password.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};

/// The name Bottleship signs in to Traefik with.
pub const NAME: &str = "bottleship";

/// The settings file, with only the password's hash in it. SHA-1 is one of
/// the few Traefik reads. It is enough because nobody chose this password: 40
/// random letters and digits can't be guessed from any hash.
pub fn file(password: &str) -> String {
    let hash = STANDARD.encode(digest(&SHA1_FOR_LEGACY_USE_ONLY, password.as_bytes()));
    format!(
        "# Made by Bottleship's setup script: Traefik's API, for Bottleship only.
http:
  middlewares:
    bottleship-api:
      basicAuth:
        removeHeader: true
        users:
          - \"{NAME}:{{SHA}}{hash}\"
  routers:
    bottleship-api:
      entryPoints:
        - traefik
      rule: PathPrefix(`/api`)
      service: api@internal
      middlewares:
        - bottleship-api
"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_hash_is_in_the_file() {
        let file = file("abc");
        // The known SHA-1 of "abc".
        assert!(file.contains("\"bottleship:{SHA}qZk+NkcGgWq6PiVxeFDCbJzQ2J0=\""));
        assert!(!file.contains("abc"));
    }
}
