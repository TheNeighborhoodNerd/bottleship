//! The lines a chat server needs to sign people in through a login service
//! (#525, #526). Bottleship only writes them out to be pasted: it changes
//! nothing on those servers and never asks for the secret. Each set was tried
//! as docs/MATRIX.md and docs/MASTODON.md say. Nothing here may switch on the
//! taking over of an existing account.

/// The name of the service Bottleship itself uses.
pub const POCKET_ID: &str = "Pocket ID";

/// Synapse with its own sign-in (homeserver.yaml).
pub const SYNAPSE: &str = r#"oidc_providers:
  - idp_id: bottleship_login
    idp_name: "{name}"
    issuer: "{issuer}"
    client_id: "{client}"
    client_secret: "…"      # the secret from the service
    scopes: ["openid", "profile", "email"]
    allow_existing_users: false
    user_mapping_provider:
      config:
        localpart_template: "{{ user.preferred_username }}""#;

/// Synapse behind Matrix Authentication Service (its config.yaml).
pub const SYNAPSE_MAS: &str = r#"upstream_oauth2:
  providers:
    - id: 01ARZ3NDEKTSV4RRFFQ69G5FAV   # any new ULID
      human_name: "{name}"
      issuer: "{issuer}"
      client_id: "{client}"
      client_secret: "…"      # the secret from the service
      token_endpoint_auth_method: client_secret_basic
      scope: "openid profile email"
      claims_imports:
        localpart:
          action: require
          template: "{{ user.preferred_username }}""#;

/// Tuwunel (tuwunel.toml); `{callback}` is its redirect address.
pub const TUWUNEL: &str = r#"[[global.identity_provider]]
brand = "{brand}"
name = "{name}"
client_id = "{client}"
client_secret = "…"      # the secret from the service
issuer_url = "{issuer}"
callback_url = "{callback}""#;

/// Mastodon (.env.production), without the line that trusts addresses.
pub const MASTODON: &str = "OIDC_ENABLED=true
OIDC_DISPLAY_NAME={name}
OIDC_ISSUER={issuer}
OIDC_DISCOVERY=true
OIDC_SCOPE=openid,profile,email
OIDC_UID_FIELD=preferred_username
OIDC_CLIENT_ID={client}
OIDC_CLIENT_SECRET=…      # the secret from the service
OIDC_REDIRECT_URI={site}/auth/auth/openid_connect/callback";

/// Added for Pocket ID only: Mastodon then takes the address unchecked.
pub const MASTODON_TRUSTS_EMAIL: &str = "\nOIDC_SECURITY_ASSUME_EMAIL_IS_VERIFIED=true";

pub const SYNAPSE_REDIRECT: &str = "{site}/_synapse/client/oidc/callback";
pub const MAS_REDIRECT: &str =
    "https://auth.example.org/upstream/callback/01ARZ3NDEKTSV4RRFFQ69G5FAV";
pub const TUWUNEL_REDIRECT: &str = "{site}/_tuwunel/sso/callback/{client}";
/// Before Tuwunel 2.1.0 only this address exists.
pub const TUWUNEL_OLD_REDIRECT: &str = "{site}/_matrix/client/unstable/login/sso/callback/{client}";
pub const MASTODON_REDIRECT: &str = "{site}/auth/auth/openid_connect/callback";

/// The words in braces a template may hold, filled in on the page.
const SLOTS: [&str; 6] = ["name", "brand", "issuer", "client", "site", "callback"];

/// A template cut into plain text and slots, in order: `(text, slot)`, where
/// the slot follows the text. `{{ … }}` belongs to the server's own file.
#[must_use]
pub fn pieces(template: &str) -> Vec<(&str, Option<&'static str>)> {
    let mut out = Vec::new();
    let mut from = 0;
    for (at, _) in template.match_indices('{') {
        if at < from {
            continue;
        }
        let rest = &template[at + 1..];
        if let Some(slot) = SLOTS.iter().find(|slot| {
            rest.strip_prefix(**slot)
                .is_some_and(|after| after.starts_with('}'))
        }) {
            out.push((&template[from..at], Some(*slot)));
            from = at + slot.len() + 2;
        }
    }
    out.push((&template[from..], None));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_found_and_the_rest_is_kept() {
        assert_eq!(
            pieces("a {site}/{{ user.x }} {client}"),
            [
                ("a ", Some("site")),
                ("/{{ user.x }} ", Some("client")),
                ("", None)
            ]
        );
    }

    #[test]
    fn nothing_takes_over_an_account() {
        assert!(SYNAPSE.contains("allow_existing_users: false"));
        assert!(!SYNAPSE_MAS.contains("on_conflict"));
        assert!(!TUWUNEL.contains("trusted"));
        for lines in [MASTODON, MASTODON_TRUSTS_EMAIL] {
            assert!(!lines.contains("REATTACH"));
        }
    }
}
