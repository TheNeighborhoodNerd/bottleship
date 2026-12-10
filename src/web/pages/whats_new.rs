//! "What's new" (#491): the window after an update, the page with every
//! version's notes, **Got it**, and the two switches (the site's in
//! Settings → General, each person's on their account page).
//!
//! The window is drawn by the page frame ([`crate::web::ui`]) from
//! [`Ui::whats_new`], which the gate fills only for signed-in people on
//! Bottleship's own pages. Without scripts it is a box at the top of the
//! page; `shell.js` makes it a modal dialog.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, UserSession};
use crate::web::pages::common::{
    ACCOUNT, ACCOUNT_WHATS_NEW, ADMIN_SETTINGS_WHATS_NEW, WHATS_NEW, WHATS_NEW_SEEN, next_page,
    redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, notice, page, submit_button};
use crate::web::{Context, Posted, now};
use crate::whats_new::Notes;

/// Pages where the window never shows: signing in and out, invites and
/// first-run set-up (nobody is settled in yet), and the "What's new" page
/// itself, which already shows it all.
pub fn never_here(path: &str) -> bool {
    [
        "/login",
        "/logout",
        "/join",
        "/setup",
        "/confirm",
        "/invite",
        WHATS_NEW,
        WHATS_NEW_SEEN,
    ]
    .iter()
    .any(|prefix| {
        path.strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// One version's notes: the part for everyone, then, for admins, the
/// admins' part under `admins_heading`.
fn version_body(notes: &Notes, is_admin: bool, admins_heading: Markup) -> Markup {
    html! {
        @if let Some(everyone) = &notes.everyone {
            (everyone)
        }
        @if is_admin && let Some(admins) = &notes.admins {
            (admins_heading)
            (admins)
        }
    }
}

/// The window, for the page frame. Nothing when there are no notes.
pub fn window(ui: &Ui) -> Markup {
    let Some(newest) = ui.whats_new.first() else {
        return html! {};
    };
    let is_admin = ui.whats_new_admin;
    let version = newest.version.to_string();
    html! {
        dialog.whats-new #whats-new open aria-labelledby="whats-new-title" {
            h2 #whats-new-title tabindex="-1" { (ui.t_with(Text::WhatsNewTitle, &version)) }
            @for (index, notes) in ui.whats_new.iter().enumerate() {
                section.whats-new-version {
                    @if index > 0 {
                        h3 { (ui.t_with(Text::WhatsNewVersionHeading, &notes.version.to_string())) }
                    }
                    (version_body(notes, is_admin, html! { h4.whats-new-admins { (ui.t(Text::WhatsNewForAdmins)) } }))
                }
            }
            div.whats-new-actions {
                form method="post" action=(WHATS_NEW_SEEN) novalidate {
                    input type="hidden" name="back" value=(&*ui.here);
                    button.button type="submit" { (ui.t(Text::WhatsNewGotIt)) }
                }
                a href=(WHATS_NEW) { (ui.t(Text::WhatsNewAllLink)) }
            }
        }
    }
}

/// `GET /whats-new`: every version's notes, newest first, and this
/// person's switch.
pub async fn show(who: UserSession, context: Context) -> Response {
    let auth = &context.state.auth;
    let (wanted, site_on) = match (
        auth.whats_new_wanted(who.account_id()).await,
        auth.whats_new_on().await,
    ) {
        (Ok(wanted), Ok(on)) => (wanted, on),
        (Err(error), _) | (_, Err(error)) => return server_error(error),
    };
    let is_admin = matches!(
        context.session,
        Some(crate::auth::Session::Admin(_) | crate::auth::Session::TwoStepAdmin(_))
    );
    let saved = context.query.get("notice") == Some("saved");
    let ui = Ui::current();
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::WhatsNewPageTitle), crate::web::ui::PageHead::lead(ui.t(Text::WhatsNewPageIntro))))
        @if saved {
            (notice(&ui, NoticeKind::Done, Text::WhatsNewPersonalSavedNotice))
        }
        @for notes in crate::whats_new::up_to_running().filter(|notes| notes.has_any_for(is_admin)) {
            @let version = notes.version.to_string();
            section.whats-new-version aria-labelledby=(format!("version-{version}")) {
                h2 id=(format!("version-{version}")) { (ui.t_with(Text::WhatsNewVersionHeading, &version)) }
                (version_body(notes, is_admin, html! { h3.whats-new-admins { (ui.t(Text::WhatsNewForAdmins)) } }))
            }
        }
        (personal_switch(&ui, wanted, site_on))
    };
    page(&ui, Text::WhatsNewPageTitle, false, main)
}

/// This person's own switch, on the "What's new" page and the account page.
pub fn personal_switch(ui: &Ui, wanted: bool, site_on: bool) -> Markup {
    html! {
        h2 #whats-new-heading { (ui.t(Text::WhatsNewPersonalHeading)) }
        p { (ui.t(Text::WhatsNewPersonalIntro)) }
        @if !site_on {
            p { (ui.t(Text::WhatsNewSiteOffNote)) }
        }
        form method="post" action=(ACCOUNT_WHATS_NEW) novalidate {
            input type="hidden" name="back" value=(&*ui.here);
            div.field {
                div.choices {
                    div.choice {
                        input type="checkbox" id="whats_new_wanted" name="wanted" value="on"
                            autocomplete="off" checked[wanted];
                        label.label for="whats_new_wanted" { (ui.t(Text::WhatsNewPersonalLabel)) }
                    }
                }
            }
            (submit_button(ui, Text::WhatsNewPersonalSaveButton))
        }
    }
}

/// Where a form sends the person back to: the page they were on, else
/// `fallback`.
fn back(answers: &crate::web::form::FormAnswers, fallback: &str) -> String {
    next_page(answers.get("back").unwrap_or("")).unwrap_or_else(|| fallback.to_string())
}

/// `POST /account/whats-new/seen`: **Got it**.
pub async fn seen(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    match context.state.auth.whats_new_seen(&who).await {
        Err(error) => server_error(error),
        Ok(()) => redirect(&back(&answers, "/")),
    }
}

/// `POST /account/whats-new`: this person's own switch.
pub async fn save_wanted(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let wanted = answers.get("wanted") == Some("on");
    match context.state.auth.set_whats_new_wanted(&who, wanted).await {
        Err(error) => server_error(error),
        Ok(()) => {
            let to = back(&answers, ACCOUNT);
            let path = to.split(['?', '#']).next().unwrap_or("");
            let notice = if path == ACCOUNT {
                "whats_new_saved"
            } else {
                "saved"
            };
            redirect(&format!("{path}?notice={notice}#whats-new-heading"))
        }
    }
}

/// `POST /admin/settings/whats-new`: the site's switch.
pub async fn save_site(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let on = answers.get("whats_new") == Some("on");
    match context
        .state
        .auth
        .set_whats_new_on(&who, on, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect("/admin/settings?notice=whats_new_saved#whats-new-heading"),
    }
}

/// The site's switch, for Settings → General.
pub fn site_section(ui: &Ui, on: bool) -> Markup {
    html! {
        (crate::web::ui::section(ui, "whats-new-heading", Text::WhatsNewSiteHeading, Some(html! { (ui.t(Text::WhatsNewSiteIntro)) }), html! {
            (crate::web::ui::change_fold(ui, html! { (ui.t(if on { Text::SettingsNowOn } else { Text::SettingsNowOff })) }, false, html! {
            form method="post" action=(ADMIN_SETTINGS_WHATS_NEW) novalidate {
                fieldset.field {
                    legend.label { (ui.t(Text::WhatsNewSiteHeading)) }
                    div.choices {
                        div.choice {
                            input type="checkbox" id="whats_new" name="whats_new" value="on"
                                checked[on];
                            label for="whats_new" { (ui.t(Text::WhatsNewSiteLabel)) }
                        }
                    }
                }
                (submit_button(ui, Text::WhatsNewSiteSaveButton))
            }
            }))
        }))
    }
}
