//! A person's own account page, and signing out (roadmap step 5, f28).
//!
//! Everyone signed in has one: admins and members alike. It shows who they
//! are, whether two-factor is on, and every browser that is signed in to the
//! account, each with a button to end it. People who suspect someone else got
//! in can sign out everywhere with one button.

use axum::response::Response;
use maud::html;

use crate::auth::{
    EmailChange, MIN_PASSWORD_CHARS, OwnEmailRefused, PasswordChangeOutcome, SecondStep,
    SessionInfo, UserSession,
};
use crate::web::clock::Moment;
use crate::web::pages::common::{
    ACCOUNT, ACCOUNT_DATA, ACCOUNT_DELETE, ACCOUNT_EMAIL, ACCOUNT_LOOK, ACCOUNT_MENU, ADMIN_MENU,
    CHANGE_PASSWORD, SIGN_IN, SIGN_OUT_EVERYWHERE, TWO_FACTOR_REMOVE, TWO_FACTOR_START, answer,
    button_with_value, end_session_cookie, next_page, problem_for, redirect, server_error,
    with_cookie,
};
use crate::web::pages::email_links::{LinkSent, send_confirm};
use crate::web::pages::setup::password_problem;
use crate::web::pages::two_factor::wait_text;
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, danger_button, field_problem, hidden_field,
    notice, page, problem_list, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// `GET /account`.
pub async fn show(who: UserSession, context: Context) -> Response {
    // Only these exact words are understood, so the address can't be used to
    // put a message of someone's choosing on the page.
    let message = match context.query.get("notice") {
        Some("two_factor_removed") => Some((NoticeKind::Done, Text::TwoFactorRemovedNotice)),
        Some("session_ended") => Some((NoticeKind::Done, Text::SessionEndedNotice)),
        Some("session_gone") => Some((NoticeKind::Important, Text::SessionAlreadyGoneNotice)),
        Some("password_changed") => Some((NoticeKind::Done, Text::PasswordChangedNotice)),
        Some("choose_password") => Some((NoticeKind::Important, Text::ChooseYourPasswordNotice)),
        Some("email_sent") => Some((NoticeKind::Done, Text::EmailSavedSentNotice)),
        Some("email_no_mail") => Some((NoticeKind::Important, Text::EmailSavedNoMailNotice)),
        Some("email_failed") => Some((NoticeKind::Important, Text::EmailSavedFailedNotice)),
        Some("email_removed") => Some((NoticeKind::Done, Text::EmailRemovedNotice)),
        Some("email_unchanged") => Some((NoticeKind::Done, Text::EmailUnchangedNotice)),
        Some("look_saved") => Some((NoticeKind::Done, Text::AccountLookSavedNotice)),
        Some("menu_saved") => Some((NoticeKind::Done, Text::AccountMenuSavedNotice)),
        Some("whats_new_saved") => Some((NoticeKind::Done, Text::WhatsNewPersonalSavedNotice)),
        Some("start_saved") => Some((NoticeKind::Done, Text::StartPageSavedNotice)),
        Some("app_asked") => Some((NoticeKind::Done, Text::AccountAppAskedNotice)),
        Some("apps_failed") => Some((NoticeKind::Important, Text::AccountAppsFailedNotice)),
        Some("choice_saved") => Some((NoticeKind::Done, Text::PrivacyChoiceSaved)),
        Some("passkey_added") => Some((NoticeKind::Done, Text::PasskeyAddedNotice)),
        Some("passkey_removed") => Some((NoticeKind::Done, Text::PasskeyRemovedNotice)),
        Some("passkey_last") => Some((NoticeKind::Important, Text::PasskeyLastNotice)),
        Some("passkey_second_step") => Some((NoticeKind::Important, Text::PasskeySecondStepNotice)),
        Some(word) => super::other_logins::notice_for(word),
        None => None,
    };
    // Where to go once the password is chosen (see `change_password`).
    let next = next_page(context.query.get("next").unwrap_or("")).unwrap_or_default();
    render(&who, &context, message, &[], &next).await
}

/// The account page, with a message and any problems to fix on its forms.
/// `next` is the page to open once the password is changed, if any.
pub async fn render(
    who: &UserSession,
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
    next: &str,
) -> Response {
    let auth = &context.state.auth;
    let summary = match auth.account_summary(who).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(SIGN_IN),
        Ok(Some(summary)) => summary,
    };
    let sessions = match auth.sessions_of(who, now()).await {
        Err(error) => return server_error(error),
        Ok(sessions) => sessions,
    };
    let email = match auth.own_email(who).await {
        Err(error) => return server_error(error),
        Ok(email) => email,
    };
    let ways = match auth.ways_in(who).await {
        Err(error) => return server_error(error),
        Ok(ways) => ways,
    };
    let personal = match auth.personal_look(who.account_id()).await {
        Err(error) => return server_error(error),
        Ok(personal) => personal,
    };
    let (whats_new_wanted, whats_new_on) = match (
        auth.whats_new_wanted(who.account_id()).await,
        auth.whats_new_on().await,
    ) {
        (Ok(wanted), Ok(on)) => (wanted, on),
        (Err(error), _) | (_, Err(error)) => return server_error(error),
    };
    // The live fun theme's colour sets (step 26), and this person's choice.
    let live = Ui::current();
    let scene_sets = live.sets();
    let own_set = match auth.personal_colour_set(who.account_id()).await {
        Ok(own) => own,
        Err(error) => return server_error(error),
    };
    // Collections this person may change without being an admin (step 27b).
    let editable = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => match context.state.collections().editable_by(&viewer).await {
            Err(error) => return server_error(error),
            Ok(found) => found,
        },
    };
    let own_choices = {
        let account = who.account_id().get();
        match context
            .state
            .db
            .read(move |db| crate::privacy::choices(db, account))
            .await
        {
            Err(error) => return server_error(crate::auth::AuthError::Db(error)),
            Ok(found) => found,
        }
    };
    let passkeys = match auth.passkeys_of(who.account_id()).await {
        Err(error) => return server_error(error),
        Ok(passkeys) => passkeys,
    };
    let passkey_domain = match auth.passkey_domain().await {
        Err(error) => return server_error(error),
        Ok(domain) => domain,
    };
    let providers = context.state.oidc.providers().await.unwrap_or_default();
    let jellyfin = context.state.jellyfin.is_connected().await;
    let plex = context.state.plex.is_connected().await;
    let current = match &context.token {
        Some(token) => match auth.session_id_of(token.as_str(), now()).await {
            Err(error) => return server_error(error),
            Ok(id) => id,
        },
        None => None,
    };
    // The one in use first, then the newest used; only the newest 20 unless
    // the person asks for all (a long-lived account can have hundreds).
    let (sessions, cut_from) = shown_sessions(
        sessions,
        current,
        context.query.get("sessions") == Some("all"),
    );

    let access_end = match auth.own_access_end(who, now()).await {
        Err(error) => return server_error(error),
        Ok(end) => end,
    };
    let apps = super::app_access::account_section(context, who.account_id().get()).await;
    // The reports this person sent to the admins, with replies (#468).
    let reporter = who.account_id().get();
    let own_reports = match context
        .state
        .db
        .read(move |db| crate::reports::own(db, reporter))
        .await
    {
        Ok(own) => own,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let start_section = match &context.session {
        Some(session) => super::start_page::own_section(context, session).await,
        None => maud::html! {},
    };
    let agreed_on = {
        let own = who.account_id().get();
        context
            .state
            .db
            .read(move |db| crate::welcome_rules::agreement_of(db, own))
            .await
            .ok()
            .flatten()
    };
    // An admin made the account or reset its password: the one they were
    // given stands in for the current one until they choose their own.
    let must_choose = match auth.must_change_password(who.account_id()).await {
        Err(error) => return server_error(error),
        Ok(must) => must && summary.external.is_none(),
    };
    let ui = Ui::current();
    let rank_text = crate::web::pages::admin_users::rank_text(summary.rank);
    // A person who must choose a password first (#575) gets this form at the
    // top, open: with it folded shut far down the page they could not leave.
    let password_section = if summary.external.is_none() {
        html! {
        h2 { (ui.t(Text::ChangePasswordHeading)) }
        (crate::web::ui::add_form(&ui, Text::ChangePasswordButton, must_choose || !problems.is_empty() || !next.is_empty(), html! {
                form method="post" action=(CHANGE_PASSWORD) novalidate {
                @if !next.is_empty() {
                    (hidden_field("next", next))
                }
                (text_field(&ui, &TextField {
                    name: "current_password",
                    label: if must_choose {
                        Text::GivenPasswordLabel
                    } else {
                        Text::CurrentPasswordLabel
                    },
                    hint: must_choose.then_some(Text::GivenPasswordHint),
                    value: "",
                    problem: problem_for(problems, "current_password"),
                    autocomplete: "current-password",
                    input: InputKind::Password,
                }))
                (text_field(&ui, &TextField {
                    name: "new_password",
                    label: Text::NewPasswordLabel,
                    hint: Some(Text::PasswordHintNew { min: MIN_PASSWORD_CHARS }),
                    value: "",
                    problem: problem_for(problems, "new_password"),
                    autocomplete: "new-password",
                    input: InputKind::Password,
                }))
                (text_field(&ui, &TextField {
                    name: "new_password_again",
                    label: Text::NewPasswordAgainLabel,
                    hint: None,
                    value: "",
                    problem: problem_for(problems, "new_password_again"),
                    autocomplete: "new-password",
                    input: InputKind::Password,
                }))
                (submit_button(&ui, Text::ChangePasswordButton))
            }
        }))
        }
    } else {
        html! {}
    };
    let main = html! {
        (problem_list(&ui, problems))
        h1 { (ui.t(Text::AccountTitle)) }
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        } @else if must_choose {
            // After a form that didn't go through, too: the page is the same.
            (notice(&ui, NoticeKind::Important, Text::ChooseYourPasswordNotice))
        }
        @if must_choose {
            (password_section)
        }
        @if summary.role == crate::auth::Role::Admin && summary.second_step_ways == 1 {
            (notice(&ui, NoticeKind::Important, Text::OneSecondStepWayNotice))
        }

        h2 { (ui.t(Text::AccountDetailsHeading)) }
        dl {
            dt { (ui.t(Text::SignedInAsLabel)) }
            dd { (summary.username) }
            dt { (ui.t(Text::RoleLabel)) }
            dd { (ui.t(rank_text)) }
        }
        @if let Some(until) = access_end {
            p #access-ends {
                (ui.t(Text::AccountAccessEnds)) (' ')
                (crate::web::clock::day(until, &ui.time_zone)) (".")
            }
        }

        @if let Some((_, at)) = agreed_on {
            p #rules-agreed { (ui.t(Text::JoinRulesAgreedOn)) (' ') (crate::web::clock::day(at, &ui.time_zone)) (".") }
        }

        (apps)

        (start_section)

        @if !editable.is_empty() {
            h2 { (ui.t(Text::AccountCollectionsHeading)) }
            ul {
                @for collection in &editable {
                    li { a href=(format!("{}?c={}", crate::web::pages::common::COLLECTION, collection.slug)) { (collection.name) } }
                }
            }
        }

        h2 #look-heading { (ui.t(Text::AccountLookHeading)) }
        p { (ui.t(Text::AccountLookIntro)) }
        form method="post" action=(ACCOUNT_LOOK) {
            fieldset.field {
                legend.label { (ui.t(Text::AccountLookLegend)) }
                div.choices {
                    @for (value, text, on) in [
                        ("high_contrast", Text::AccountLookHighContrast, personal.high_contrast),
                        ("larger_text", Text::AccountLookLargerText, personal.larger_text),
                        ("less_motion", Text::AccountLookLessMotion, personal.less_motion),
                    ] {
                        @let id = format!("look-{value}");
                        div.choice {
                            input type="checkbox" id=(id) name="look" value=(value)
                                autocomplete="off" checked[on];
                            label.label for=(id) { (ui.t(text)) }
                        }
                    }
                }
            }
            @if !scene_sets.is_empty() {
                fieldset.field aria-describedby="colour-set-hint" {
                    legend.label { (ui.t(Text::AccountColourSetLegend)) }
                    p.hint #colour-set-hint { (ui.t(Text::AccountColourSetHint)) }
                    // The same swatches as the Look page and the menu.
                    div.set-choices {
                        div.set-choice {
                            input type="radio" id="colour-set-site" name="colour_set" value="site"
                                autocomplete="off" checked[own_set.is_none()];
                            label for="colour-set-site" { span { (ui.t(Text::AccountColourSetSite)) } }
                        }
                        @for set in scene_sets {
                            @let id = format!("colour-set-{}", set.key);
                            div.set-choice {
                                input type="radio" id=(id) name="colour_set" value=(set.key)
                                    autocomplete="off" checked[own_set.as_deref() == Some(set.key.as_str())];
                                label for=(id) {
                                    (crate::web::shell::set_swatch(set))
                                    span { (set.name) }
                                }
                            }
                        }
                    }
                }
            }
            div.field {
                label.label for="rows" { (ui.t(Text::AccountRowsLabel)) }
                p.hint #rows-hint { (ui.t(Text::AccountRowsHint)) }
                select.text-input #rows name="rows" aria-describedby="rows-hint" autocomplete="off" {
                    option value="" selected[personal.rows.is_none()] { (ui.t(Text::AccountRowsUsual)) }
                    @for size in crate::web::user_table::PAGE_SIZES.into_iter().chain([crate::web::user_table::ALL]) {
                        option value=(crate::web::user_table::size_word(size)) selected[personal.rows == Some(size)] {
                            (crate::web::pieces::words::size_label(size))
                        }
                    }
                }
            }
            (submit_button(&ui, Text::AccountLookSave))
        }

        (super::whats_new::personal_switch(&ui, whats_new_wanted, whats_new_on))

        // Each person's own menu (#324), the same in every theme. Admins
        // set it in Settings (2026-11-26); members here, their settings.
        @if ui.shell.who == crate::web::shell::Who::Admin {
            h2 #menu-heading { (ui.t(Text::AccountMenuHeading)) }
            p { a href=(ADMIN_MENU) { (ui.t(Text::AccountMenuInSettings)) } }
        } @else {
            (menu_section(&ui, false))
        }

        h2 #two-factor-heading { (ui.t(Text::TwoFactorHeading)) }
        @match summary.second_step {
            SecondStep::NotSetUp => {
                p { (ui.t(Text::TwoFactorOffBody)) }
                @if !ways.has_password {
                    p { (ui.t(Text::TwoFactorNoPasswordProof)) }
                }
                // Where to go once it is on (#631). In the address, so a wrong
                // password doesn't lose it.
                @let then = next_page(context.query.get("then").unwrap_or(""));
                @let start = then.map_or_else(
                    || TWO_FACTOR_START.to_string(),
                    |then| [TWO_FACTOR_START, "?then=", &crate::web::form::percent_encode(&then)].concat(),
                );
                form method="post" action=(start) novalidate {
                    (super::other_logins::proof_field(&ui, &ways, problems, "two_factor_proof"))
                    (submit_button(&ui, Text::TwoFactorStartButton))
                }
            }
            SecondStep::SetUp => {
                p { (ui.t(Text::TwoFactorOnBody)) }
                p { (ui.t(Text::TwoFactorRemoveIntro)) }
                // No Bottleship password to type for a Jellyfin account: an admin
                // turns two-factor off for them (a review of step 17).
                @if summary.external.is_some() {
                    p { (ui.t(Text::TwoFactorAskAdmin)) }
                } @else if !summary.may_remove_second_step {
                    p { (ui.t(Text::RemoveOnlineRefused)) }
                } @else {
                form method="post" action=(TWO_FACTOR_REMOVE) novalidate {
                    (text_field(&ui, &TextField {
                        name: "remove_password",
                        label: Text::RemovePasswordLabel,
                        hint: None,
                        value: "",
                        problem: problem_for(problems, "remove_password"),
                        autocomplete: "current-password",
                        input: InputKind::Password,
                    }))
                    (secondary_button(&ui, Text::RemoveButton, None))
                }
                }
            }
        }

        (super::passkeys::section(&ui, &super::passkeys::SectionView {
            passkeys: &passkeys,
            domain: passkey_domain.as_deref(),
            ways: &ways,
            has_codes: summary.second_step == SecondStep::SetUp,
            problems,
        }))

        h2 #email-heading { (ui.t(Text::EmailHeading)) }
        p { (ui.t(Text::EmailIntro)) }
        @match &email {
            None => p { (ui.t(Text::EmailNone)) },
            Some(email) => dl {
                dt { (ui.t(Text::EmailLabel)) }
                dd { (email.address) }
                dt { (ui.t(Text::EmailStateLabel)) }
                dd {
                    @if email.confirmed {
                        (ui.t(Text::EmailConfirmedShort))
                    } @else {
                        (ui.t(Text::EmailWaitingShort))
                    }
                }
            },
        }
        @if summary.external.is_some() {
            p { (ui.t(Text::EmailAskAdmin)) }
        } @else {
        (crate::web::ui::add_form(&ui, Text::EmailSaveButton, !problems.is_empty() || email.is_none(), html! {
                form method="post" action=(ACCOUNT_EMAIL) novalidate {
                (text_field(&ui, &TextField {
                    name: "email",
                    label: Text::EmailLabel,
                    hint: Some(Text::EmailHint),
                    value: email.as_ref().map_or("", |email| email.address.as_str()),
                    problem: problem_for(problems, "email"),
                    autocomplete: "email",
                    input: InputKind::Username,
                }))
                (text_field(&ui, &TextField {
                    name: "email_password",
                    label: Text::CurrentPasswordLabel,
                    hint: None,
                    value: "",
                    problem: problem_for(problems, "email_password"),
                    autocomplete: "current-password",
                    input: InputKind::Password,
                }))
                (submit_button(&ui, Text::EmailSaveButton))
            }
        }))
        }

        (super::other_logins::ways_section(&ui, &super::other_logins::WaysView {
            ways: &ways,
            providers: &providers,
            jellyfin,
            plex,
            problems,
        }))
        @if !must_choose {
            (password_section)
        }

        h2 #sessions-heading { (ui.t(Text::SessionsHeading)) }
        p { (ui.t(Text::SessionsIntro)) }
        ul.sessions {
            @for session in &sessions {
                (session_row(&ui, session, current == Some(session.id)))
            }
        }
        @if let Some(all) = cut_from {
            p.hint { (ui.t_with(Text::SessionsNewest, &sessions.len().to_string())) }
            p { a href=(SESSIONS_ALL) { (ui.t_with(Text::SessionsShowAll, &all.to_string())) } }
        }
        form method="post" action=(SIGN_OUT_EVERYWHERE) {
            (secondary_button(&ui, Text::SignOutEverywhereButton, None))
        }
        p.hint { (ui.t(Text::SignOutEverywhereHint)) }

        h2 #places-heading { (ui.t(Text::AccountPlacesHeading)) }
        p { a href=(crate::web::pages::common::ACCOUNT_PLACES) { (ui.t(Text::AccountPlacesLink)) } }
        @if !own_choices.is_empty() {
            h2 #choices-heading { (ui.t(Text::PrivacyChoicesHeading)) }
            (super::privacy::choices_form(&ui, &own_choices, ACCOUNT))
        }

        h2 #data-heading { (ui.t(Text::AccountDataHeading)) }
        p { (ui.t(Text::AccountDataIntro)) }
        @if !ways.has_password {
            p { (ui.t(Text::DataNoPasswordProof)) }
        }
        form method="post" action=(ACCOUNT_DATA) novalidate {
            (super::other_logins::proof_field(&ui, &ways, problems, "data_proof"))
            (secondary_button(&ui, Text::DownloadDataButton, None))
        }

        (super::reports::yours(&ui, &own_reports))
        h2 #delete-heading { (ui.t(Text::DeleteAccountHeading)) }
        @if summary.owner {
            p { (ui.t(Text::DeleteAccountOwner)) }
        } @else {
            p { (ui.t(Text::DeleteAccountIntro)) }
            @if !ways.links.is_empty() {
                p { (ui.t(Text::DeleteAccountExternal)) }
            }
            @if !ways.has_password {
                p { (ui.t(Text::DeleteNoPasswordProof)) }
            }
            form method="post" action=(ACCOUNT_DELETE) novalidate {
                (super::other_logins::proof_field(&ui, &ways, problems, "delete_proof"))
                @let understand_problem = problem_for(problems, "understand");
                div.choice {
                    input type="checkbox" id="understand" name="understand" value="1"
                        aria-invalid=[understand_problem.map(|_| "true")]
                        aria-describedby=[understand_problem.map(|_| "understand-problem")];
                    label for="understand" { (ui.t(Text::DeleteAccountUnderstandLabel)) }
                }
                @if let Some(problem) = understand_problem {
                    (field_problem(&ui, Some("understand-problem"), problem))
                }
                (danger_button(&ui, Text::DeleteAccountButton))
            }
        }
    };
    page(&ui, Text::AccountTitle, !problems.is_empty(), main)
}

/// The most sign-ins listed until the person asks for all of them.
const SESSIONS_SHOWN: usize = 20;
/// The account page with every sign-in listed.
const SESSIONS_ALL: &str = "/account?sessions=all#sessions-heading";

/// The sign-ins to list: the one in use first, the rest as they came (newest
/// used first), and at most [`SESSIONS_SHOWN`] unless `all`. The second part
/// is how many there are in all when some are left out.
fn shown_sessions(
    mut sessions: Vec<SessionInfo>,
    current: Option<i64>,
    all: bool,
) -> (Vec<SessionInfo>, Option<usize>) {
    // A stable sort: only the one in use moves.
    sessions.sort_by_key(|session| current != Some(session.id));
    let total = sessions.len();
    if all || total <= SESSIONS_SHOWN {
        return (sessions, None);
    }
    sessions.truncate(SESSIONS_SHOWN);
    (sessions, Some(total))
}

fn session_row(ui: &Ui, session: &SessionInfo, is_this_browser: bool) -> maud::Markup {
    let started = Moment::in_zone(session.created_at, &ui.time_zone);
    let last_used = Moment::in_zone(session.last_seen_at, &ui.time_zone);
    // Read out only by screen readers, so each sign-out button says which
    // browser it is for.
    html! {
        li {
            dl {
                dt { (ui.t(Text::SessionStarted)) }
                dd { time datetime=(started.machine) { (started.shown) } }
                dt { (ui.t(Text::SessionLastUsed)) }
                dd { time datetime=(last_used.machine) { (last_used.shown) } }
            }
            @if is_this_browser {
                p { strong { (ui.t(Text::SessionThisBrowser)) } }
            } @else {
                (button_with_value(
                    ui,
                    "/account/sign-out-one",
                    "session_id",
                    &session.id.to_string(),
                    Text::SignOutOneButton,
                    Some((Text::SignOutOneContext, &last_used.shown)),
                ))
            }
        }
    }
}

/// `POST /logout`: signs out this browser.
pub async fn sign_out(_who: UserSession, posted: Posted) -> Response {
    let context = posted.context;
    if let Some(token) = &context.token
        && let Err(error) = context
            .state
            .auth
            .sign_out(token.as_str(), context.from, now())
            .await
    {
        return server_error(error);
    }
    signed_out(&context, "/login?notice=signed_out").await
}

/// `POST /account/sign-out-one`: signs out one of the person's other
/// browsers.
pub async fn sign_out_one(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "session_id").parse::<i64>() else {
        return redirect(ACCOUNT);
    };
    let auth = &context.state.auth;
    let ended = match auth.log_out_one(&who, id, context.from, now()).await {
        Err(error) => return server_error(error),
        Ok(ended) => ended,
    };
    if !ended {
        return redirect("/account?notice=session_gone");
    }
    // If it was this very browser (the page offers no button for that, but a
    // form can be sent by hand), its cookie is dead now and should go too.
    let own = match &context.token {
        Some(token) => auth.session_id_of(token.as_str(), now()).await,
        None => Ok(None),
    };
    match own {
        Err(error) => server_error(error),
        Ok(None) => signed_out(&context, "/login?notice=signed_out").await,
        Ok(Some(_)) => redirect("/account?notice=session_ended"),
    }
}

/// `POST /account/password`: changes the person's own password.
pub async fn change_password(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let problem = |field: &'static str, text: Text| [Problem { field, text }];
    let new = answer(&answers, "new_password");
    let next = next_page(answer(&answers, "next")).unwrap_or_default();
    if new != answer(&answers, "new_password_again") {
        let problems = problem("new_password_again", Text::PasswordsDiffer);
        return render(&who, &context, None, &problems, &next).await;
    }
    // Only a signed-in browser can reach this page, so it has a token.
    let Some(token) = context.token.clone() else {
        return redirect(SIGN_IN);
    };
    let outcome = context
        .state
        .auth
        .change_password(
            &who,
            token.as_str(),
            answer(&answers, "current_password"),
            new,
            context.from,
            now(),
        )
        .await;
    let problems = match outcome {
        Err(error) => return server_error(error),
        // On to the page they were opening when they were asked to choose
        // a password, if there was one.
        Ok(PasswordChangeOutcome::Changed) if !next.is_empty() => return redirect(&next),
        Ok(PasswordChangeOutcome::Changed) => return redirect("/account?notice=password_changed"),
        Ok(PasswordChangeOutcome::WrongPassword) => {
            problem("current_password", Text::WrongPassword)
        }
        Ok(PasswordChangeOutcome::TooManyTries { wait_seconds }) => {
            problem("current_password", wait_text(wait_seconds))
        }
        Ok(PasswordChangeOutcome::Refused(refused)) => {
            problem("new_password", password_problem(refused))
        }
        Ok(PasswordChangeOutcome::SameAsCurrent) => {
            problem("new_password", Text::NewPasswordSameAsCurrent)
        }
    };
    render(&who, &context, None, &problems, &next).await
}

/// `POST /account/email`: sets the person's own address, or removes it
/// when the box is empty. Needs their password (E5).
pub async fn save_email(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let typed = answer(&answers, "email").trim();
    let outcome = context
        .state
        .auth
        .set_own_email(
            &who,
            answer(&answers, "email_password"),
            (!typed.is_empty()).then_some(typed),
            context.from,
            now(),
        )
        .await;
    let problem = |field: &'static str, text: Text| [Problem { field, text }];
    let problems = match outcome {
        Err(error) => return server_error(error),
        Ok(Ok(EmailChange::Saved {
            address,
            confirm_code,
        })) => {
            return match send_confirm(&context, &address, &confirm_code).await {
                LinkSent::Sent => redirect("/account?notice=email_sent"),
                LinkSent::NoMail => redirect("/account?notice=email_no_mail"),
                LinkSent::Failed => redirect("/account?notice=email_failed"),
            };
        }
        Ok(Ok(EmailChange::Removed)) => return redirect("/account?notice=email_removed"),
        Ok(Ok(EmailChange::Unchanged)) => return redirect("/account?notice=email_unchanged"),
        Ok(Ok(EmailChange::Gone)) => return redirect(SIGN_IN),
        Ok(Ok(EmailChange::NotAnAddress)) => problem("email", Text::NotAnEmailAddress),
        Ok(Err(OwnEmailRefused::WrongPassword)) => problem("email_password", Text::WrongPassword),
        Ok(Err(OwnEmailRefused::TooManyTries { wait_seconds })) => {
            problem("email_password", wait_text(wait_seconds))
        }
    };
    render(&who, &context, None, &problems, "").await
}

/// `POST /account/sign-out-everywhere`.
pub async fn sign_out_everywhere(who: UserSession, posted: Posted) -> Response {
    let context = posted.context;
    if let Err(error) = context
        .state
        .auth
        .log_out_everywhere(&who, context.from, now())
        .await
    {
        return server_error(error);
    }
    signed_out(&context, "/login?notice=signed_out_everywhere").await
}

/// Sends the browser to the sign-in page with its login cookie cleared.
async fn signed_out(context: &Context, to: &str) -> Response {
    match end_session_cookie(&context.state).await {
        Ok(cookie) => with_cookie(redirect(to), &cookie),
        Err(error) => server_error(error),
    }
}

/// `POST /account/look`: this person's own switches (high contrast, larger
/// text, less motion). They change nothing for anyone else, so no "Confirm
/// it's you"; the usual sign-in and form checks apply.
/// Saves a person's own colour set (step 26): `site`, or one of the live
/// theme's own sets. Anything else is refused, so nothing but a known key
/// is stored. `None` when saved; otherwise the answer to send instead.
async fn save_colour_set(context: &Context, who: &UserSession, wanted: &str) -> Option<Response> {
    let auth = &context.state.auth;
    let live = Ui::current();
    let set = match wanted {
        "site" => None,
        key if live.sets().iter().any(|set| set.key == key) => Some(key.to_string()),
        _ => {
            return Some(axum::response::IntoResponse::into_response(
                axum::http::StatusCode::BAD_REQUEST,
            ));
        }
    };
    auth.set_personal_colour_set(who, set)
        .await
        .err()
        .map(server_error)
}

/// `POST /account/colours`: a colour set picked in the account menu
/// (step 26). Only the colour set changes; the person's other look
/// switches stay as they are. Back to the page they were on.
pub async fn save_colours(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(wanted) = answers.get("colour_set") else {
        return axum::response::IntoResponse::into_response(axum::http::StatusCode::BAD_REQUEST);
    };
    if let Some(refused) = save_colour_set(&context, &who, wanted).await {
        return refused;
    }
    redirect(&next_page(answer(&answers, "back")).unwrap_or_else(|| ACCOUNT.to_string()))
}

pub async fn save_look(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let ticked = |word: &str| answers.all("look").any(|value| value == word);
    let look = crate::auth::PersonalLook {
        high_contrast: ticked("high_contrast"),
        larger_text: ticked("larger_text"),
        less_motion: ticked("less_motion"),
        // Anything else, the empty choice included, is each list's own.
        rows: answers
            .get("rows")
            .and_then(crate::web::user_table::size_from),
    };
    // The colour set (step 26), only when the form had the choice: "site",
    // or one of the live theme's own sets. Anything else is refused.
    if let Some(wanted) = answers.get("colour_set")
        && let Some(refused) = save_colour_set(&context, &who, wanted).await
    {
        return refused;
    }
    match context.state.auth.set_personal_look(&who, look).await {
        Err(error) => server_error(error),
        Ok(()) => redirect(&format!("{}?notice=look_saved#look-heading", ACCOUNT)),
    }
}

/// `GET /admin/menu`: Settings, Menubar, for an admin's own menu.
pub async fn admin_menu(_who: crate::auth::AdminSession, context: Context) -> Response {
    let ui = Ui::current();
    let saved = context.query.get("notice") == Some("menu_saved");
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::AdminMenuLink), crate::web::ui::PageHead::lead(ui.t(Text::AccountMenuIntro)).id("menu-heading")))
        @if saved {
            (notice(&ui, NoticeKind::Done, Text::AccountMenuSavedNotice))
        }
        (menu_section(&ui, true))
    };
    page(&ui, Text::AdminMenuLink, false, main)
}

/// The id of the form that chooses where the links go.
const LINKS_FORM: &str = "menubar-links";

/// Where the links to pages and subdomains go: along the top or down the
/// side. Only the Default theme has a top bar for them; in the others this
/// says they are always at the side.
fn links_place(ui: &Ui, back: &str) -> maud::Markup {
    html! {
        h2 #top-heading { (ui.t(Text::MenubarLinksHeading)) }
        @if crate::web::shell::is_default(ui) {
            // Its Save button is at the foot of the page, beside Reset menu.
            form #(LINKS_FORM) method="post" action=(crate::web::pages::view::ACCOUNT_VIEW) novalidate {
                fieldset.field {
                    legend.label { (ui.t(Text::MenubarLinksLegend)) }
                    div.choices {
                        @for (value, text, on) in [
                            ("1", Text::MenubarLinksTop, ui.shell.top_tabs),
                            ("0", Text::MenubarLinksSide, !ui.shell.top_tabs),
                        ] {
                            @let id = format!("links-{value}");
                            div.choice {
                                input type="radio" id=(id) name="top" value=(value) autocomplete="off" checked[on];
                                label for=(id) { (ui.t(text)) }
                            }
                        }
                    }
                }
                (crate::web::ui::hidden_field("back", back))
            }
        } @else {
            p { (ui.t(Text::MenubarLinksOnlyDefault)) }
        }
    }
}

/// Menubar (#324): where the links go, then every page that leads somewhere
/// for this person, each shown or hidden and put in order. Plain forms, so
/// it works with no JavaScript. Admins have it in Settings, members on their
/// account page.
fn menu_section(ui: &Ui, in_settings: bool) -> maud::Markup {
    use crate::sidebar::personal::MenuChange;
    use crate::web::pages::row_order;
    use crate::web::shell::{Who, menu_icon, menu_label};
    let menu = &ui.shell.menu;
    let last = menu.len().saturating_sub(1);
    let also = in_settings.then_some(("from", "settings"));
    let back = if in_settings {
        [ADMIN_MENU, "#top-heading"].concat()
    } else {
        [ACCOUNT, "#top-heading"].concat()
    };
    html! {
        @if !in_settings {
            h2 #menu-heading { (ui.t(Text::AccountMenuHeading)) }
            @if !menu.is_empty() { p.hint { (ui.t(Text::AccountMenuIntro)) } }
        }
        (links_place(ui, &back))
        // A member with no shared board has no items to choose.
        @if !menu.is_empty() {
            h2 #menu-items { (ui.t(Text::MenubarItemsHeading)) }
            @if ui.shell.who == Who::Admin {
                p.hint { (ui.t(Text::AccountMenuSettingsPinned)) }
            }
            (crate::web::pages::admin::table_box("menu-items", html! {
                table.users.ordered.menubar-rows {
                    thead {
                        tr {
                            (row_order::heading(ui))
                            th scope="col" { (ui.t(Text::SidebarColName)) }
                            th scope="col" { (ui.t(Text::ColumnShowing)) }
                            th scope="col" { span.visually-hidden { (ui.t(Text::ColumnActions)) } }
                        }
                    }
                    tbody {
                        @for (index, entry) in menu.iter().enumerate() {
                            @let name = ui.t(menu_label(entry.item));
                            @let toggle = if entry.shown { MenuChange::Hide(entry.item) } else { MenuChange::Show(entry.item) };
                            tr {
                                (row_order::cell(ui, &row_order::Place {
                                    action: ACCOUNT_MENU,
                                    id: entry.item.word(),
                                    also,
                                    name: &name,
                                    first: index == 0,
                                    last: index == last,
                                }))
                                th scope="row" {
                                    span.menu-name {
                                        (crate::web::shell::icon(menu_icon(entry.item)))
                                        span { (name) }
                                    }
                                }
                                td { (ui.t(if entry.shown { Text::AccountMenuShownWord } else { Text::AccountMenuHiddenWord })) }
                                td.users-actions {
                                    (menu_button(ui, also, toggle, if entry.shown { Text::AccountMenuHideButton } else { Text::AccountMenuShowButton }, &name))
                                }
                            }
                        }
                    }
                }
            }))
            (row_order::script(ui))
        }
        // One row at the foot: Save for where the links go (the items above
        // save themselves as they are changed), then Reset menu.
        @let can_save = crate::web::shell::is_default(ui);
        @if can_save || !menu.is_empty() {
            div.card.menubar-actions {
                @if can_save {
                    button.button type="submit" form=(LINKS_FORM) { (ui.t(Text::MenubarLinksSave)) }
                }
                @if !menu.is_empty() {
                    (menu_button(ui, also, MenuChange::Reset, Text::AccountMenuResetButton, ""))
                }
            }
        }
    }
}

/// One button of the menu, in a form of its own. The item's name is read out
/// after the words ("Hide Status").
fn menu_button(
    ui: &Ui,
    also: Option<(&'static str, &str)>,
    change: crate::sidebar::personal::MenuChange,
    text: Text,
    name: &str,
) -> maud::Markup {
    html! {
        form method="post" action=(ACCOUNT_MENU) novalidate {
            @if let Some((field, value)) = also { (crate::web::ui::hidden_field(field, value)) }
            button.button.button-secondary type="submit" name="change" value=(change.word()) {
                (ui.t(text))
                @if !name.is_empty() {
                    span.visually-hidden { (' ') (name) }
                }
            }
        }
    }
}

/// `POST /account/menu`: one change to the person's own menu (#324), from
/// Account or, with `back`, from a form that returns to the page (the pages'
/// own pin buttons were removed 2026-12-03). Only the
/// words of real changes to items that lead somewhere for this person are
/// taken; anything else is refused.
pub async fn save_menu(who: UserSession, posted: Posted) -> Response {
    use crate::sidebar::personal::{MenuChange, PersonalMenu};
    let Posted { context, answers } = posted;
    // A button says its change; the order cell says an item and a move.
    let asked = match answers.get("change") {
        Some(word) => MenuChange::from_word(word),
        None => crate::web::pages::row_order::step(&answers)
            .and_then(|step| MenuChange::from_step(answer(&answers, "id"), step)),
    };
    let Some(change) = asked else {
        return axum::response::IntoResponse::into_response(axum::http::StatusCode::BAD_REQUEST);
    };
    let ui = Ui::current();
    let offered: Vec<_> = ui.shell.menu.iter().map(|entry| entry.item).collect();
    let named = match change {
        MenuChange::Reset => None,
        MenuChange::Show(item)
        | MenuChange::Hide(item)
        | MenuChange::Up(item)
        | MenuChange::Down(item)
        | MenuChange::To(item, _) => Some(item),
    };
    if named.is_some_and(|item| !offered.contains(&item)) {
        return axum::response::IntoResponse::into_response(axum::http::StatusCode::BAD_REQUEST);
    }
    // With `back` (formerly a page's own "Add to my menu" button, #323 h): only show or hide,
    // and the way back must be exactly where that item leads for this
    // person, so it can never send them to another page or site.
    let back = match answers.get("back") {
        None => None,
        Some(asked) => {
            let leads_to = match change {
                MenuChange::Show(item) | MenuChange::Hide(item) => ui
                    .shell
                    .menu
                    .iter()
                    .find(|entry| entry.item == item)
                    .map(|entry| entry.href),
                _ => None,
            };
            match leads_to {
                Some(href) if href == asked => Some(href),
                _ => {
                    return axum::response::IntoResponse::into_response(
                        axum::http::StatusCode::BAD_REQUEST,
                    );
                }
            }
        }
    };
    let admin = matches!(
        context.session,
        Some(crate::auth::Session::Admin(_) | crate::auth::Session::TwoStepAdmin(_))
    );
    match PersonalMenu::new(context.state.db.clone())
        .change(who.account_id(), admin, change, offered)
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => match back {
            Some(href) => redirect(href),
            // The script only needs to know that it was saved.
            None if matches!(change, MenuChange::To(..)) => {
                axum::response::IntoResponse::into_response(axum::http::StatusCode::NO_CONTENT)
            }
            None if admin && answers.get("from") == Some("settings") => {
                redirect(&[ADMIN_MENU, "?notice=menu_saved"].concat())
            }
            None => redirect(&[ACCOUNT, "?notice=menu_saved#menu-heading"].concat()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: i64) -> SessionInfo {
        SessionInfo {
            id,
            created_at: id,
            last_seen_at: id,
            passed_second_step: false,
        }
    }

    /// Newest used first, as the query gives them.
    fn newest_first(count: i64) -> Vec<SessionInfo> {
        (1..=count).rev().map(session).collect()
    }

    #[test]
    fn the_one_in_use_comes_first_and_stays_in_the_twenty() {
        let (shown, all) = shown_sessions(newest_first(50), Some(3), false);
        assert_eq!(shown.len(), SESSIONS_SHOWN);
        assert_eq!(shown[0].id, 3);
        // The rest keep their order: 50, 49, ...
        assert_eq!(shown[1].id, 50);
        assert_eq!(shown[19].id, 32);
        assert_eq!(all, Some(50));
    }

    #[test]
    fn asking_for_all_lists_all_and_a_short_list_has_nothing_to_show() {
        let (shown, all) = shown_sessions(newest_first(50), Some(3), true);
        assert_eq!((shown.len(), all), (50, None));
        assert_eq!(shown[0].id, 3);
        let (shown, all) = shown_sessions(newest_first(20), None, false);
        assert_eq!((shown.len(), all), (20, None));
        // No browser in use known (a token that just ended): nothing moves.
        assert_eq!(shown[0].id, 20);
    }
}
