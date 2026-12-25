//! "Files from other sites" (#464, 2026-12-03): the part of a page's or
//! subdomain's settings that lists the outside sites its
//! upload asks for, which are blocked, and lets an admin allow one site at a
//! time, with a clear warning, and stop allowing it again.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::sites::allowed::{Allowed, MAX_ALLOWED, Place};
use crate::sites::outside::OutsideSite;
use crate::web::pages::common::{
    ADMIN_OUTSIDE_ALLOW, ADMIN_OUTSIDE_KEEP_LOCAL, ADMIN_OUTSIDE_STOP, ADMIN_PAGE, ADMIN_SITE,
    answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, TextField, Ui, hidden_field, notice, secondary_button, submit_button,
    text_field,
};
use crate::web::{Context, Posted, now};

/// The panel. `found` is what the live upload asks for; `allowed`, the
/// sites allowed for `place`.
pub fn panel(
    ui: &Ui,
    place: Place,
    found: &[OutsideSite],
    allowed: &[String],
    message: Option<(NoticeKind, Text)>,
) -> Markup {
    let blocked: Vec<&OutsideSite> = found
        .iter()
        .filter(|site| !allowed.contains(&site.host))
        .collect();
    let word = place.word();
    html! {
        h2 #outside { (ui.t(Text::OutsideHeading)) }
        @if let Some((kind, text)) = message {
            (notice(ui, kind, text))
        }
        p { (ui.t(Text::OutsideIntro)) }
        @if !blocked.is_empty() {
            (notice(ui, NoticeKind::Important, Text::OutsideBlocked))
            @if blocked.iter().any(|site| site.kinds.iter().any(|kind| crate::sites::keep_local::is_kept(*kind))) {
                form.outside-keep method="post" action=(ADMIN_OUTSIDE_KEEP_LOCAL) {
                    (hidden_field("place", &word))
                    p.hint #outside-keep-hint { (ui.t(Text::OutsideKeepLocalHint)) }
                    button.button type="submit" aria-describedby="outside-keep-hint" { (ui.t(Text::OutsideKeepLocalButton)) }
                }
            }
            (super::admin_page_html::ai_prompt(ui, "ai-fix", Text::AiFixSummary, Text::AiFixHint,
                &crate::sites::ai_help::fix_prompt(blocked.iter().copied())))
            dl.outside-sites {
                @for site in &blocked {
                    dt { code { (site.host) } }
                    dd {
                        (ui.t(Text::OutsideKinds { bits: site.bits() }))
                        @if let Some(company) = crate::sites::trackers::company(&site.host) {
                            p.outside-tracker { (ui.t_with(Text::OutsideTracker, company)) }
                        }
                        form.outside-allow method="post" action=(ADMIN_OUTSIDE_ALLOW) {
                            (hidden_field("place", &word))
                            (hidden_field("host", &site.host))
                            (secondary_button(ui, Text::OutsideAllowButton, Some((Text::OutsideSiteContext, &site.host))))
                        }
                    }
                }
            }
        }
        @if !allowed.is_empty() {
            h3 #outside-allowed { (ui.t(Text::OutsideAllowedHeading)) }
            p { (ui.t(Text::OutsideAllowedNote)) }
            dl.outside-sites aria-labelledby="outside-allowed" {
                @for host in allowed {
                    dt { code { (host) } }
                    dd {
                        @if let Some(company) = crate::sites::trackers::company(host) {
                            p.outside-tracker { (ui.t_with(Text::OutsideTracker, company)) }
                        }
                        form.outside-allow method="post" action=(ADMIN_OUTSIDE_STOP) {
                            (hidden_field("place", &word))
                            (hidden_field("host", host))
                            (secondary_button(ui, Text::OutsideStopButton, Some((Text::OutsideSiteContext, host))))
                        }
                    }
                }
            }
        }
        // A site the page reaches only from a script isn't found above.
        form method="post" action=(ADMIN_OUTSIDE_ALLOW) novalidate {
            (hidden_field("place", &word))
            (text_field(ui, &TextField {
                name: "host",
                label: Text::OutsideAnotherLabel,
                hint: Some(Text::OutsideAnotherHint),
                value: "",
                problem: None,
                autocomplete: "off",
                input: InputKind::Username,
            }))
            (submit_button(ui, Text::OutsideAllowButton))
        }
    }
}

/// The message the address names, if it is one of the panel's answers.
fn message(query: &crate::web::form::FormAnswers) -> Option<(NoticeKind, Text)> {
    let number = |name: &str| {
        query
            .get(name)
            .and_then(|number| number.parse::<usize>().ok())
            .unwrap_or(0)
    };
    Some(match query.get("notice")? {
        "outside_allowed" => (NoticeKind::Done, Text::OutsideAllowedNotice),
        "outside_stopped" => (NoticeKind::Done, Text::OutsideStoppedNotice),
        "outside_bad_name" => (NoticeKind::Important, Text::OutsideBadName),
        "outside_too_many" => (
            NoticeKind::Important,
            Text::OutsideTooMany { max: MAX_ALLOWED },
        ),
        "kept_local" => (
            NoticeKind::Done,
            Text::OutsideKeptNotice {
                kept: number("kept"),
                failed: number("failed"),
            },
        ),
        "kept_nothing" => (NoticeKind::Important, Text::OutsideNothingToKeep),
        "kept_none" => (
            NoticeKind::Important,
            Text::OutsideNoneDownloaded {
                failed: number("failed"),
            },
        ),
        "kept_refused" => (NoticeKind::Important, Text::OutsideKeepRefused),
        _ => return None,
    })
}

/// `POST /admin/outside/keep-local`: "Keep it local".
pub async fn keep_local(who: AdminSession, posted: Posted) -> Response {
    use crate::sites::allowed::KeptLocal;
    let Posted { context, answers } = posted;
    let Some(place) = Place::from_word(answer(&answers, "place")) else {
        return redirect(crate::web::pages::common::ADMIN_HOME);
    };
    let title = match place {
        Place::Page(id) => match context
            .pages()
            .get(&who, crate::content::PageId::new(id))
            .await
        {
            Err(error) => return server_error(error),
            Ok(None) => return redirect(crate::web::pages::common::ADMIN_HOME),
            Ok(Some(page)) => page.title,
        },
        _ => String::new(),
    };
    match context
        .sites()
        .keep_local(
            &who,
            place,
            title,
            crate::sites::keep_local::download,
            context.from,
            now(),
        )
        .await
    {
        Err(error) => server_error(error),
        Ok(KeptLocal::Kept(report)) => redirect(&back(
            place,
            &format!(
                "kept_local&kept={}&failed={}",
                report.kept,
                report.failed.len()
            ),
        )),
        Ok(KeptLocal::NothingToKeep) => redirect(&back(place, "kept_nothing")),
        Ok(KeptLocal::NoneDownloaded(report)) => redirect(&back(
            place,
            &format!("kept_none&failed={}", report.failed.len()),
        )),
        Ok(KeptLocal::Refused(_)) => redirect(&back(place, "kept_refused")),
        Ok(KeptLocal::Gone) => redirect(crate::web::pages::common::ADMIN_HOME),
    }
}

/// Back to where the panel is, with a notice.
fn back(place: Place, notice: &str) -> String {
    match place {
        Place::Page(id) => [
            ADMIN_PAGE,
            "?id=",
            &id.to_string(),
            "&notice=",
            notice,
            "#outside",
        ]
        .concat(),
        Place::Site(id) => [
            ADMIN_SITE,
            "?id=",
            &id.get().to_string(),
            "&notice=",
            notice,
            "#outside",
        ]
        .concat(),
    }
}

/// `POST /admin/outside/allow`.
pub async fn allow(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(place) = Place::from_word(answer(&answers, "place")) else {
        return redirect(crate::web::pages::common::ADMIN_HOME);
    };
    let host = answer(&answers, "host").to_string();
    match context
        .sites()
        .allow_outside(&who, place, host, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Allowed::Done) => redirect(&back(place, "outside_allowed")),
        Ok(Allowed::BadName) => redirect(&back(place, "outside_bad_name")),
        Ok(Allowed::TooMany) => redirect(&back(place, "outside_too_many")),
        Ok(Allowed::Gone) => redirect(crate::web::pages::common::ADMIN_HOME),
    }
}

/// `POST /admin/outside/stop`.
pub async fn stop(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(place) = Place::from_word(answer(&answers, "place")) else {
        return redirect(crate::web::pages::common::ADMIN_HOME);
    };
    let host = answer(&answers, "host").to_string();
    match context
        .sites()
        .stop_allowing_outside(&who, place, host, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => redirect(&back(place, "outside_stopped")),
    }
}

/// The panel for `place`, read fresh, with the notice the address names.
pub async fn for_place(context: &Context, place: Place) -> Result<Markup, crate::auth::AuthError> {
    let sites = context.sites();
    let found = sites.outside_of(place).await?;
    let allowed = sites.allowed(place).await?;
    let message = message(&context.query);
    Ok(panel(&Ui::current(), place, &found, &allowed, message))
}
