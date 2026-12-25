//! The sign-in card under a Matrix or Mastodon app's Change form (#525,
//! #526). The choices show and hide with CSS alone; the script fills in what
//! is typed and copies. Nothing is saved or sent.

use maud::{Markup, html};

use crate::chat_signin as lines;
use crate::connections::AppConnection;
use crate::web::text::Text;
use crate::web::ui::Ui;

const EXAMPLE_ISSUER: &str = "https://id.example.org";
const EXAMPLE_CLIENT: &str = "client-id";

/// What a block of lines is shown for: the choice's name and its value.
type When = (&'static str, &'static str);

struct Card<'a> {
    ui: &'a Ui,
    /// The server's own address: the one people use when the connection has
    /// it, otherwise an example to replace.
    site: String,
}

impl Card<'_> {
    fn slot(&self, slot: &'static str) -> Markup {
        html! {
            @match slot {
                "name" => {
                    span data-service="pocket" { (lines::POCKET_ID) }
                    span data-service="other" { (self.ui.t(Text::ChatSigninOtherName)) }
                }
                "brand" => {
                    span data-service="pocket" { "pocketid" }
                    span data-service="other" { "oidc" }
                }
                "issuer" => span data-fill="issuer" { (EXAMPLE_ISSUER) },
                "client" => span data-fill="client" { (EXAMPLE_CLIENT) },
                _ => span data-fill="site" { (self.site) },
            }
        }
    }

    /// A template with its slots filled; `callback` is what `{callback}`
    /// stands for.
    fn filled(&self, template: &str, callback: &str) -> Markup {
        html! {
            @for (before, slot) in lines::pieces(template) {
                (before)
                @match slot {
                    Some("callback") => (self.filled(callback, "")),
                    Some(slot) => (self.slot(slot)),
                    None => {}
                }
            }
        }
    }

    fn copy(&self, target: &str, words: Text) -> Markup {
        html! {
            button.button.button-secondary type="button" data-copy-shown=(target)
                data-copied=(self.ui.t(Text::ChatSigninCopied)) hidden { (self.ui.t(words)) }
        }
    }

    /// One set of lines with its redirect address and what to know.
    fn block(
        &self,
        when: When,
        file: Text,
        content: Markup,
        redirect: &str,
        notes: Markup,
    ) -> Markup {
        let (choice, value) = when;
        let lines_id = ["chat-lines-", value].concat();
        let redirect_id = ["chat-redirect-", value].concat();
        html! {
            div.chat-signin-out data-how=[(choice == "how").then_some(value)]
                data-ver=[(choice == "ver").then_some(value)]
                data-service=[(choice == "service").then_some(value)] {
                div {
                    h4 { (self.ui.t(file)) }
                    pre.snippet id=(lines_id) { (content) }
                    (self.copy(&lines_id, Text::ChatSigninCopyLines))
                }
                div {
                    h4 { (self.ui.t(Text::ChatSigninRedirect)) }
                    pre.snippet id=(redirect_id) { (self.filled(redirect, "")) }
                    (self.copy(&redirect_id, Text::ChatSigninCopyAddress))
                    ul.chat-signin-notes { (notes) }
                }
            }
        }
    }

    fn note(&self, text: Text) -> Markup {
        html! { li { (self.ui.t(text)) } }
    }

    fn select(&self, choice: &str, label: Text, options: &[(&str, Text)]) -> Markup {
        let id = ["chat-", choice].concat();
        html! {
            div.field {
                label.label for=(id) { (self.ui.t(label)) }
                select.text-input id=(id) data-choice=(choice) autocomplete="off" {
                    @for (value, words) in options {
                        option value=(value) { (self.ui.t(*words)) }
                    }
                }
            }
        }
    }

    fn input(&self, fill: &str, label: Text, value: &str) -> Markup {
        let id = ["chat-", fill].concat();
        html! {
            div.field {
                label.label for=(id) { (self.ui.t(label)) }
                input.text-input id=(id) type="text" data-input=(fill) value=(value)
                    autocomplete="off" spellcheck="false";
            }
        }
    }
}

/// The card's title and an example address for this kind of app, or `None`
/// for an app that has no card. Both Mastodon kinds are the same server
/// (the second only reads two more numbers), so both get the card.
fn card_for(kind: &str) -> Option<(Text, &'static str)> {
    match kind {
        "synapse" => Some((Text::ChatSigninSynapseTitle, "https://matrix.example.org")),
        "tuwunel" => Some((Text::ChatSigninTuwunelTitle, "https://matrix.example.org")),
        "mastodon" | "mastodon-admin" => {
            Some((Text::ChatSigninMastodonTitle, "https://social.example.org"))
        }
        _ => None,
    }
}

/// The card for this connection, when its app has one.
pub fn section(ui: &Ui, connection: &AppConnection) -> Markup {
    let Some((title, example)) = card_for(connection.kind.as_str()) else {
        return Markup::default();
    };
    let public = connection.public_address.as_deref();
    let card = Card {
        ui,
        site: public.map_or_else(
            || example.to_string(),
            |public| ["https://", public].concat(),
        ),
    };
    html! {
        section.card.chat-signin aria-labelledby="chat-signin-title" {
            h3 #chat-signin-title { (ui.t(title)) }
            p.hint { (ui.t(Text::ChatSigninIntro)) }
            div.chat-signin-choices {
                @if connection.kind == "synapse" {
                    (card.select("how", Text::ChatSigninHow, &[
                        ("self", Text::ChatSigninHowSynapse),
                        ("mas", Text::ChatSigninHowMas),
                    ]))
                }
                @if connection.kind == "tuwunel" {
                    (card.select("ver", Text::ChatSigninVersion, &[
                        ("new", Text::ChatSigninVersionNew),
                        ("old", Text::ChatSigninVersionOld),
                    ]))
                }
                (card.select("service", Text::ChatSigninService, &[
                    ("pocket", Text::ChatSigninPocket),
                    ("other", Text::ChatSigninOther),
                ]))
                (card.input("issuer", Text::ChatSigninIssuer, EXAMPLE_ISSUER))
                (card.input("client", Text::ChatSigninClient, EXAMPLE_CLIENT))
                (card.input("site", Text::ChatSigninSite, &card.site))
            }
            p.hint data-service="other" { (ui.t(Text::ChatSigninOtherUntried)) }
            @match connection.kind.as_str() {
                "synapse" => {
                    (card.block(("how", "self"), Text::ChatSigninFileSynapse, card.filled(lines::SYNAPSE, ""), lines::SYNAPSE_REDIRECT, html! {
                        (card.note(Text::ChatSigninNewAccount))
                        (card.note(Text::ChatSigninTwoAccounts))
                        (card.note(Text::ChatSigninNewerApps))
                    }))
                    (card.block(("how", "mas"), Text::ChatSigninFileMas, card.filled(lines::SYNAPSE_MAS, ""), lines::MAS_REDIRECT, html! {
                        (card.note(Text::ChatSigninMasAddress))
                        (card.note(Text::ChatSigninMasTaken))
                        (card.note(Text::ChatSigninMasInvites))
                        (card.note(Text::ChatSigninMasToken))
                    }))
                }
                "tuwunel" => {
                    @for (version, redirect) in [("new", lines::TUWUNEL_REDIRECT), ("old", lines::TUWUNEL_OLD_REDIRECT)] {
                        (card.block(("ver", version), Text::ChatSigninFileTuwunel, card.filled(lines::TUWUNEL, redirect), redirect, html! {
                            (card.note(Text::ChatSigninTuwunelUpdate))
                            (card.note(Text::ChatSigninTuwunelTrusted))
                            (card.note(Text::ChatSigninTuwunelProxy))
                            (card.note(Text::ChatSigninTwoAccounts))
                        }))
                    }
                }
                _ => {
                    @for (service, extra) in [("pocket", Some(lines::MASTODON_TRUSTS_EMAIL)), ("other", None)] {
                        (card.block(("service", service), Text::ChatSigninFileMastodon, html! {
                            (card.filled(lines::MASTODON, ""))
                            @if let Some(extra) = extra { (extra) }
                        }, lines::MASTODON_REDIRECT, html! {
                            (card.note(Text::ChatSigninNeverReattach))
                            (card.note(Text::ChatSigninOlderAccount))
                            (card.note(Text::ChatSigninUsernames))
                            (card.note(if extra.is_some() { Text::ChatSigninEmailTrusted } else { Text::ChatSigninEmailLeftOut }))
                        }))
                    }
                }
            }
        }
        script src=(crate::web::assets::CHAT_SIGNIN_SCRIPT_PATH) defer {}
    }
}

#[cfg(test)]
mod tests {
    use super::card_for;

    #[test]
    fn both_mastodon_kinds_get_the_card_and_other_apps_none() {
        for kind in ["synapse", "tuwunel", "mastodon", "mastodon-admin"] {
            assert!(card_for(kind).is_some(), "{kind}");
        }
        for kind in ["sonarr", "other", ""] {
            assert!(card_for(kind).is_none(), "{kind}");
        }
    }
}
