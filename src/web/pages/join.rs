//! The page an invite link opens (f47, roadmap steps 15 and 20): the person
//! chooses their own username and password, and is signed in. Anyone may
//! open it; the code is the only key. Without a code in the address (or with
//! something that isn't a code at all) the page asks for a code to type. A
//! wrong code sent with a form counts as a wrong try for the visitor's
//! address; opening a link never does.

use axum::http::HeaderValue;
use axum::http::header::REFERRER_POLICY;
use axum::response::Response;
use maud::html;

use crate::auth::{
    InviteCheck, JoinOutcome, MAX_USERNAME_CHARS, MIN_PASSWORD_CHARS, NewAccountOutcome,
    SpacesAllowed,
};
use crate::web::pages::common::{
    JOIN, JOIN_CODE, answer, problem_for, redirect, server_error, start_session, with_cookie,
    with_status,
};
use crate::web::pages::setup::{form_problems, new_account_problem};
use crate::web::pages::two_factor::wait_text;
use crate::web::text::Text;
use crate::web::ui::{
    CheckboxField, InputKind, NoticeKind, Problem, TextField, Ui, checkbox_field, hidden_field,
    notice, page, problem_list, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// `GET /join?code=…`.
pub async fn show(context: Context) -> Response {
    let code = context.query.get("code").unwrap_or("").to_string();
    match context
        .state
        .auth
        .check_invite(&code, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(InviteCheck::NotACode) => code_form(&Ui::current(), "", &[]),
        Ok(InviteCheck::NotValid) => not_valid(),
        Ok(InviteCheck::TooManyTries { wait_seconds }) => too_many_tries(wait_seconds),
        Ok(InviteCheck::Good) => {
            let offer = offer_for(&context, &code).await;
            form(&Ui::current(), &code, "", &[], &offer)
        }
    }
}

/// `POST /join/code`: a code typed by hand. A wrong code counts as a try
/// for the visitor's address; something that isn't shaped like a code does
/// not.
pub async fn submit_code(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let code = answer(&answers, "code");
    match context
        .state
        .auth
        .check_typed_invite(code, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(InviteCheck::NotACode) => {
            let problem = Problem {
                field: "code",
                text: Text::JoinCodeProblem,
            };
            code_form(&Ui::current(), code, &[problem])
        }
        // A mistyped code isn't a dead end: the box comes back with what was
        // typed, and the try is still counted.
        Ok(InviteCheck::NotValid) => {
            let problem = Problem {
                field: "code",
                text: Text::JoinCodeWrongProblem,
            };
            code_form(&Ui::current(), code, &[problem])
        }
        Ok(InviteCheck::TooManyTries { wait_seconds }) => too_many_tries(wait_seconds),
        Ok(InviteCheck::Good) => {
            let offer = offer_for(&context, code).await;
            form(&Ui::current(), code, "", &[], &offer)
        }
    }
}

/// `POST /join`.
pub async fn submit(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let code = answer(&answers, "code");
    let username = answer(&answers, "username");
    let password = answer(&answers, "password");
    let ui = Ui::current();
    // The invite first, before anything is read for the page: a made-up code
    // gets no about text, no rules and no apps, and counts as a wrong try (as
    // typing one does).
    match context
        .state
        .auth
        .check_typed_invite(code, context.from, now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(InviteCheck::NotACode | InviteCheck::NotValid) => return not_valid(),
        Ok(InviteCheck::TooManyTries { wait_seconds }) => return too_many_tries(wait_seconds),
        Ok(InviteCheck::Good) => {}
    }
    let offer = offer_for(&context, code).await;
    let problems = form_problems(
        username,
        password,
        answer(&answers, "password_again"),
        offer.spaces,
    );
    if !problems.is_empty() {
        return form(&ui, code, username, &problems, &offer);
    }
    // The tick counts for the version of the rules the form showed; the
    // server checks it against the current one inside the join.
    let agreed = (answer(&answers, "agree") == "1")
        .then(|| answer(&answers, "rules_version").parse::<i64>().ok())
        .flatten();
    let outcome = context
        .state
        .auth
        .join_with_spaces(
            code,
            username,
            password,
            agreed,
            offer.spaces,
            context.from,
            now(),
        )
        .await;
    let refused = |outcome: NewAccountOutcome| {
        let problems: Vec<Problem> = new_account_problem(outcome).into_iter().collect();
        form(&ui, code, username, &problems, &offer)
    };
    match outcome {
        Err(error) => server_error(error),
        Ok(JoinOutcome::NotValid) => not_valid(),
        Ok(JoinOutcome::TooManyTries { wait_seconds }) => too_many_tries(wait_seconds),
        Ok(JoinOutcome::RulesNotAgreed) => {
            // Shown again with the rules as they are now.
            let offer = offer_for(&context, code).await;
            let problem = Problem {
                field: "agree",
                text: Text::JoinRulesNeeded,
            };
            form(&ui, code, username, &[problem], &offer)
        }
        Ok(JoinOutcome::NameTaken) => refused(NewAccountOutcome::UsernameTaken),
        Ok(JoinOutcome::UsernameRefused(why)) => refused(NewAccountOutcome::UsernameRefused(why)),
        Ok(JoinOutcome::PasswordRefused(why)) => refused(NewAccountOutcome::PasswordRefused(why)),
        Ok(JoinOutcome::Joined(done)) => {
            // The apps the invite names: accounts with the same username and
            // password, as the page said (step 37). A failure doesn't undo
            // the join; the member is told on their account page.
            let shown: Vec<i64> = answers
                .all("app")
                .filter_map(|app| app.parse().ok())
                .collect();
            let apps: Vec<_> = offer
                .apps
                .into_iter()
                .filter(|app| shown.contains(&app.connection_id))
                .collect();
            let all_made = make_app_accounts(&context, username, &apps).await;
            // A guide the admin wrote comes first, if this member has any
            // step to see (steps can be for one app only).
            let guide = guide_for(&context, username).await;
            let next = match (all_made, guide) {
                (false, _) => APPS_FAILED.to_string(),
                (true, true) => crate::web::pages::common::WELCOME.to_string(),
                // No guide: straight to the start page (else Home).
                (true, false) => {
                    crate::web::pages::start_page::landing(&context, &done.session).await
                }
            };
            match start_session(
                &context,
                &done,
                context.token.as_ref(),
                crate::privacy::places::Way::Password,
            )
            .await
            {
                Ok(cookie) => with_cookie(redirect(&next), &cookie),
                Err(error) => server_error(error),
            }
        }
    }
}

/// The address holds the invite code: it must not be sent on to another
/// site as the "page you came from", nor to Bottleship's own Home (an
/// admin's uploaded page can read where its visitor came from).
/// `strict-origin` names only `http://address`, never the page; not
/// `no-referrer`, with which browsers send `Origin: null` on the page's own
/// form over plain http, and the CSRF check refuses it.
fn private(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(REFERRER_POLICY, HeaderValue::from_static("strict-origin"));
    response
}

/// Too many wrong codes from this address.
fn too_many_tries(wait_seconds: i64) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::JoinTitle)) }
        (notice(&ui, NoticeKind::Important, wait_text(wait_seconds)))
    };
    with_status(
        axum::http::StatusCode::TOO_MANY_REQUESTS,
        private(page(&ui, Text::JoinTitle, false, main)),
    )
}

fn not_valid() -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::InviteNotValidTitle)) }
        p { (ui.t(Text::InviteNotValidBody)) }
    };
    private(page(&ui, Text::InviteNotValidTitle, false, main))
}

/// The page that asks for a code to type.
fn code_form(ui: &Ui, code: &str, problems: &[Problem]) -> Response {
    let main = html! {
        (problem_list(ui, problems))
        h1 { (ui.t(Text::JoinCodeTitle)) }
        p { (ui.t(Text::JoinCodeIntro)) }
        form method="post" action=(JOIN_CODE) novalidate {
            (text_field(ui, &TextField {
                name: "code",
                label: Text::JoinCodeLabel,
                hint: Some(Text::JoinCodeHint),
                value: code,
                problem: problem_for(problems, "code"),
                autocomplete: "off",
                input: InputKind::Code,
            }))
            (submit_button(ui, Text::JoinCodeButton))
        }
    };
    private(page(ui, Text::JoinCodeTitle, !problems.is_empty(), main))
}

/// What an invite also does for the person joining: the apps it makes
/// accounts in (step 37), and how long their access lasts (#315).
struct Offer {
    apps: Vec<crate::onboarding::AppOffer>,
    /// Days of access counted from joining; `None` means no end.
    access_days: Option<u16>,
    /// What an admin wrote to show before joining (Task 19).
    before: crate::welcome_rules::JoinRules,
    /// Whether names may have spaces (Jellyfin connected).
    spaces: SpacesAllowed,
}

/// Plain paragraphs: blank lines split them; nothing is read as HTML.
fn paragraphs(text: &str) -> maud::Markup {
    html! {
        @for part in text.split("\n\n").map(str::trim).filter(|part| !part.is_empty()) {
            p.join-text { (part) }
        }
    }
}

async fn offer_for(context: &Context, code: &str) -> Offer {
    let before = context
        .state
        .db
        .read(crate::welcome_rules::get)
        .await
        .unwrap_or_default();
    let spaces = SpacesAllowed::for_new_names(&context.state.jellyfin).await;
    let Ok(Some(opened)) = context
        .state
        .auth
        .invite_for_code(code, context.from, now())
        .await
    else {
        return Offer {
            apps: Vec::new(),
            access_days: None,
            before,
            spaces,
        };
    };
    let invite = opened.id;
    let apps = context
        .state
        .db
        .read(move |db| crate::onboarding::invite_apps(db, invite))
        .await
        .unwrap_or_default();
    Offer {
        apps,
        access_days: opened.access_days,
        before,
        spaces,
    }
}

fn form(ui: &Ui, code: &str, username: &str, problems: &[Problem], offer: &Offer) -> Response {
    let apps = &offer.apps;
    let main = html! {
        (problem_list(ui, problems))
        h1 { (ui.t(Text::JoinTitle)) }
        p { (ui.t(Text::JoinIntro)) }
        @if !offer.before.about.is_empty() {
            section.join-about aria-labelledby="join-about" {
                h2 #join-about { (ui.t(Text::JoinAboutLabel)) }
                (paragraphs(&offer.before.about))
            }
        }
        @if let Some(days) = offer.access_days {
            p #access-lasts { (ui.t(Text::JoinAccessLasts { days: i64::from(days) })) }
        }
        // Before joining: which apps get an account, where, and what each
        // is sent (step 37).
        @if !apps.is_empty() {
            div.notice.notice-important #apps {
                p { (ui.t(Text::JoinAppsIntro)) }
                ul {
                    @for app in apps {
                        li { strong { (app.name) } (' ') code { (app.address) } }
                    }
                }
                p { (ui.t(Text::JoinAppsSent)) }
            }
        }
        form method="post" action=(JOIN) novalidate {
            (hidden_field("code", code))
            @if offer.before.needs_agreement() {
                section.join-rules aria-labelledby="join-rules" {
                    h2 #join-rules { (ui.t(Text::JoinRulesLabel)) }
                    div.notice.notice-important { (paragraphs(&offer.before.rules)) }
                    (hidden_field("rules_version", &offer.before.version.to_string()))
                    (checkbox_field(ui, &CheckboxField {
                        name: "agree",
                        label: Text::JoinRulesAgree,
                        hint: None,
                        checked: false,
                    }))
                }
            }
            // Only the apps shown here are used (review, 2026-11-18).
            @for app in apps {
                (hidden_field("app", &app.connection_id.to_string()))
            }
            (text_field(ui, &TextField {
                name: "username",
                label: Text::UsernameLabel,
                hint: Some(username_hint(offer.spaces)),
                value: username,
                problem: problem_for(problems, "username"),
                autocomplete: "username",
                input: InputKind::Username,
            }))
            (text_field(ui, &TextField {
                name: "password",
                label: Text::PasswordLabel,
                hint: Some(Text::PasswordHintNew { min: MIN_PASSWORD_CHARS }),
                value: "",
                problem: problem_for(problems, "password"),
                autocomplete: "new-password",
                input: InputKind::Password,
            }))
            (text_field(ui, &TextField {
                name: "password_again",
                label: Text::PasswordAgainLabel,
                hint: None,
                value: "",
                problem: problem_for(problems, "password_again"),
                autocomplete: "new-password",
                input: InputKind::Password,
            }))
            (submit_button(ui, Text::JoinButton))
        }
    };
    private(page(ui, Text::JoinTitle, !problems.is_empty(), main))
}

/// Whether the person who just joined has welcome steps to see.
async fn guide_for(context: &Context, username: &str) -> bool {
    let wanted = username.trim().to_string();
    context
        .state
        .db
        .read(move |db| {
            let account = rusqlite::OptionalExtension::optional(db.query_row(
                crate::onboarding::ACCOUNT_BY_NAME,
                [&wanted],
                |row| row.get::<_, i64>(0),
            ))?;
            match account {
                Some(account) => crate::welcome::any_for_member(db, account),
                None => Ok(false),
            }
        })
        .await
        .unwrap_or(false)
}

/// Where a member goes when an app account couldn't be made.
const APPS_FAILED: &str = "/account?notice=apps_failed#apps";

/// Makes the new member's accounts in the invite's apps, each with a new
/// random password they see once on their account page. Gives whether all
/// were made.
async fn make_app_accounts(
    context: &Context,
    username: &str,
    apps: &[crate::onboarding::AppOffer],
) -> bool {
    if apps.is_empty() {
        return true;
    }
    let wanted = username.trim().to_string();
    let account = context
        .state
        .db
        .read(move |db| {
            rusqlite::OptionalExtension::optional(db.query_row(
                crate::onboarding::ACCOUNT_BY_NAME,
                [&wanted],
                |row| row.get::<_, i64>(0),
            ))
        })
        .await;
    let Ok(Some(account)) = account else {
        return false;
    };
    let (widgets, git) = (
        context.state.auth.widget_sealer(),
        context.state.auth.git_sealer(),
    );
    let mut all = true;
    for app in apps {
        all &= matches!(
            crate::onboarding::make_with_new_password(
                &context.state.db,
                &widgets,
                &git,
                account,
                username.trim(),
                app.connection_id,
                context.from,
                now(),
            )
            .await,
            Ok(true)
        );
    }
    all
}

/// The username hint, which says spaces are fine when they are.
pub(crate) fn username_hint(spaces: SpacesAllowed) -> Text {
    match spaces {
        SpacesAllowed::No => Text::UsernameHintNew {
            max: MAX_USERNAME_CHARS,
        },
        SpacesAllowed::SingleBetweenWords => Text::UsernameHintSpaces {
            max: MAX_USERNAME_CHARS,
        },
    }
}
