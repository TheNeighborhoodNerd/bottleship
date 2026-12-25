//! Passkeys on the screens (step 39): the account page's section, and the
//! buttons on the sign-in and confirm pages. The ceremonies themselves run
//! through `static/passkeys.js` and `crate::web::passkeys`; removing one is
//! an ordinary form.

use maud::{Markup, html};

use super::common::{
    ACCOUNT_PASSKEYS_FINISH, ACCOUNT_PASSKEYS_REMOVE, ACCOUNT_PASSKEYS_START,
    CONFIRM_PASSKEY_START, SIGN_IN_PASSKEY_ANY_FINISH, SIGN_IN_PASSKEY_ANY_START,
    SIGN_IN_PASSKEY_FINISH, SIGN_IN_PASSKEY_START, problem_for,
};
use crate::auth::{MAX_PASSKEYS, PasskeyListed, Ways};
use crate::web::clock::Moment;
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, Problem, TextField, Ui, hidden_field, secondary_button, text_field,
};

/// What the account page's Passkeys section shows.
pub struct SectionView<'a> {
    pub passkeys: &'a [PasskeyListed],
    /// Bottleship's domain when online (passkeys usable), else `None`.
    pub domain: Option<&'a str>,
    pub ways: &'a Ways,
    /// Two-factor codes are on: adding a passkey asks for one (#514).
    pub has_codes: bool,
    pub problems: &'a [Problem],
}

/// The words the script needs, as attributes.
fn words(ui: &Ui) -> [(&'static str, String); 9] {
    [
        ("name", ui.t(Text::PasskeyNameMissing).into_owned()),
        ("username", ui.t(Text::PasskeyUsernameFirst).into_owned()),
        ("cancelled", ui.t(Text::PasskeyCancelled).into_owned()),
        ("failed", ui.t(Text::PasskeyFailed).into_owned()),
        ("working", ui.t(Text::PasskeyWorking).into_owned()),
        ("registered", ui.t(Text::PasskeyAlreadyAdded).into_owned()),
        ("site", ui.t(Text::PasskeyWrongSite).into_owned()),
        ("password", ui.t(Text::PasskeyPasswordFirst).into_owned()),
        ("server", ui.t(Text::PasskeyServerProblem).into_owned()),
    ]
}

/// The part the script brings to life: the button (hidden without it), a
/// line for news, and the "needs a browser that supports passkeys" line.
/// `auto`: the two addresses of passkey autofill (sign-in only).
fn ceremony(
    ui: &Ui,
    mode: &str,
    (start, finish): (&str, &str),
    auto: Option<(&str, &str)>,
    button: Text,
) -> Markup {
    let [
        name,
        username,
        cancelled,
        failed,
        working,
        registered,
        site,
        password,
        server,
    ] = words(ui);
    html! {
        div.passkey data-passkey=(mode) data-start=(start) data-finish=(finish)
            data-auto-start=[auto.map(|(start, _)| start)]
            data-auto-finish=[auto.map(|(_, finish)| finish)]
            data-word-name=(name.1) data-word-username=(username.1)
            data-word-cancelled=(cancelled.1) data-word-failed=(failed.1)
            data-word-working=(working.1) data-word-registered=(registered.1)
            data-word-site=(site.1) data-word-password=(password.1)
            data-word-server=(server.1) {
            p data-passkey-needs { (ui.t(Text::PasskeyNeedsBrowser)) }
            // Beside Sign in it is the quieter of the two.
            button.button.button-secondary[mode == "sign-in"] type="button" hidden data-passkey-go { (ui.t(button)) }
            p.notice role="status" hidden data-passkey-status {}
        }
        script src=(crate::web::assets::SIMPLEWEBAUTHN_SCRIPT_PATH) defer {}
        script src=(crate::web::assets::PASSKEYS_SCRIPT_PATH) defer {}
    }
}

/// The proof box for a passkey form: the password, or nothing for an account
/// without one (a recent sign-in proves it then).
fn proof(ui: &Ui, ways: &Ways, problems: &[Problem], name: &'static str) -> Markup {
    super::other_logins::proof_field(ui, ways, problems, name)
}

/// The account page's Passkeys section.
pub fn section(ui: &Ui, view: &SectionView<'_>) -> Markup {
    html! {
        h2 #passkeys { (ui.t(Text::PasskeysHeading)) }
        p { (ui.t(Text::PasskeysIntro)) }
        @if view.domain.is_none() {
            p { (ui.t(Text::PasskeysNeedOnline)) }
        }
        @if view.passkeys.is_empty() {
            p { (ui.t(Text::PasskeysNone)) }
        } @else {
            ul.passkey-list {
                // The first row with a form keeps the plain `id`.
                @let first = view.passkeys.iter().position(|passkey| !passkey.here || view.ways.count() > 1);
                @for (row, passkey) in view.passkeys.iter().enumerate() {
                    @let added = Moment::in_zone(passkey.added_at, &ui.time_zone);
                    li {
                        strong { (passkey.name) }
                        dl {
                            dt { (ui.t(Text::PasskeyAddedLabel)) }
                            dd { time datetime=(added.machine) { (added.shown) } }
                            dt { (ui.t(Text::PasskeyLastUsedLabel)) }
                            dd {
                                @match passkey.last_used_at {
                                    Some(at) => {
                                        @let used = Moment::in_zone(at, &ui.time_zone);
                                        time datetime=(used.machine) { (used.shown) }
                                    }
                                    None => (ui.t(Text::PasskeyNeverUsed)),
                                }
                            }
                        }
                        @if !passkey.here {
                            p { (ui.t_with(Text::PasskeyElsewhere, &passkey.domain)) }
                        }
                        // One that can't be used here is never the last way in.
                        @if !passkey.here || view.ways.count() > 1 {
                            form method="post" action=(ACCOUNT_PASSKEYS_REMOVE) novalidate {
                                (hidden_field("id", &passkey.id.to_string()))
                                (super::other_logins::proof_field_in_row(
                                    ui,
                                    view.ways,
                                    view.problems,
                                    "passkey_remove_proof",
                                    if first == Some(row) { 0 } else { row + 1 },
                                ))
                                (secondary_button(ui, Text::PasskeyRemoveButton, Some((Text::PasskeyRemoveContext, passkey.name.as_str()))))
                            }
                        }
                    }
                }
            }
        }
        @if view.domain.is_some() && view.passkeys.len() < MAX_PASSKEYS {
            form #passkey-add method="post" action=(ACCOUNT_PASSKEYS_START) novalidate {
                (text_field(ui, &TextField {
                    name: "passkey_name",
                    label: Text::PasskeyNameLabel,
                    hint: Some(Text::PasskeyNameHint),
                    value: "",
                    problem: problem_for(view.problems, "passkey_name"),
                    autocomplete: "off",
                    input: InputKind::Text,
                }))
                (proof(ui, view.ways, view.problems, "passkey_proof"))
                @if view.has_codes {
                    (text_field(ui, &TextField {
                        name: "passkey_code",
                        label: Text::CodeLabel,
                        hint: Some(Text::ConfirmCodeHint),
                        value: "",
                        problem: None,
                        autocomplete: "one-time-code",
                        input: InputKind::Code,
                    }))
                }
                (ceremony(ui, "add", (ACCOUNT_PASSKEYS_START, ACCOUNT_PASSKEYS_FINISH), None, Text::PasskeyAddButton))
            }
        } @else if view.domain.is_some() {
            p { (ui.t(Text::PasskeyFull)) }
        }
    }
}

/// "Sign in with a passkey", inside the sign-in form (it reads the username
/// typed there). Only once Bottleship is online.
pub fn sign_in_button(ui: &Ui) -> Markup {
    ceremony(
        ui,
        "sign-in",
        (SIGN_IN_PASSKEY_START, SIGN_IN_PASSKEY_FINISH),
        Some((SIGN_IN_PASSKEY_ANY_START, SIGN_IN_PASSKEY_ANY_FINISH)),
        Text::PasskeySignInButton,
    )
}

/// "Confirm with a passkey", inside the confirm form (it sends the form once
/// the passkey checks out).
pub fn confirm_button(ui: &Ui, finish: &str) -> Markup {
    ceremony(
        ui,
        "confirm",
        (CONFIRM_PASSKEY_START, finish),
        None,
        Text::PasskeyConfirmButton,
    )
}

/// `POST /account/passkeys/remove`: removes one of the account's passkeys
/// (proof it's you first), never the last way in.
pub async fn remove(
    who: crate::auth::UserSession,
    posted: crate::web::request::Posted,
) -> axum::response::Response {
    use crate::auth::PasskeyRemoved;
    use crate::web::pages::common::{answer, redirect, server_error};
    let crate::web::request::Posted { context, answers } = posted;
    if let Err(response) = super::other_logins::proved(
        &who,
        &context,
        answer(&answers, "passkey_remove_proof"),
        "passkey_remove_proof",
        "passkeys",
    )
    .await
    {
        return *response;
    }
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect("/account#passkeys");
    };
    match context
        .state
        .auth
        .passkey_remove(&who, id, context.from, crate::web::now())
        .await
    {
        Err(error) => server_error(error),
        Ok(PasskeyRemoved::Removed) => redirect("/account?notice=passkey_removed#passkeys"),
        Ok(PasskeyRemoved::LastWay) => redirect("/account?notice=passkey_last#passkeys"),
        Ok(PasskeyRemoved::SecondStepNeeded) => {
            redirect("/account?notice=passkey_second_step#passkeys")
        }
        Ok(PasskeyRemoved::NotFound) => redirect("/account#passkeys"),
    }
}
