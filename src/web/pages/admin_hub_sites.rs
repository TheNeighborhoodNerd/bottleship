//! The sites of the hub in the admin backend (step 48a): a site's Details
//! (its name, its address, whether it is live, and removing it), adding a
//! site, and remembering which groups an admin left open in the menu.
//!
//! The rules are in [`crate::hub_site`]. Serving another site's address is
//! not here: until it is built (steps 48c and 48d), every site added is "Not
//! live yet", and nothing here touches DNS or Caddy.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use maud::html;

use crate::addresses::InUse;
use crate::auth::{AdminSession, TwoStepAdminSession};
use crate::caddy::DomainRefused;
use crate::hub_site::{AddRefused, DomainProblem, HubSite, HubSiteId, NAME_MAX, NameRefused};
use crate::sites::AddressRefused;
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_BACKUPS, ADMIN_BRANDING, ADMIN_CADDY, ADMIN_HOME, ADMIN_HUB_SITE, ADMIN_HUB_SITE_NEW,
    ADMIN_HUB_SITE_REMOVE, ADMIN_HUB_SITE_TAKE_OVER, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, danger_button, hidden_field, notice,
    notice_with, page, problem_list, submit_button, text_field, text_field_hinted,
};
use crate::web::{Context, Posted, now};

/// "Not live yet" (or "Live") with its reason, in words.
async fn site_of(context: &Context) -> Result<Option<HubSite>, crate::auth::AuthError> {
    context.state.hub_sites().get(context.site()).await
}

/// `GET /admin/site`: the Details of the site being edited.
pub async fn details(_who: AdminSession, context: Context) -> Response {
    render_details(&context, &[], None).await
}

async fn render_details(
    context: &Context,
    problems: &[Problem],
    asked_notice: Option<&str>,
) -> Response {
    let site = match site_of(context).await {
        Err(error) => return server_error(error),
        // The gate only ever gives a site that exists.
        Ok(None) => return redirect(ADMIN_HOME),
        Ok(Some(site)) => site,
    };
    let served = match context.state.hub_sites().served().await {
        Ok(served) => served,
        Err(error) => return server_error(error),
    };
    let live = site.is_live(&served);
    let ui = Ui::current();
    let asked = asked_notice.or_else(|| context.query.get("notice"));
    let message = match asked {
        Some("added") => Some(notice_with(
            &ui,
            NoticeKind::Important,
            Text::HubSiteAddedNotice,
            &site.domain,
        )),
        Some("renamed") => Some(notice_with(
            &ui,
            NoticeKind::Done,
            Text::SiteRenamedNotice,
            &site.name,
        )),
        Some("removed") => Some(notice(&ui, NoticeKind::Done, Text::SiteRemovedNotice)),
        Some("main") => Some(notice(&ui, NoticeKind::Important, Text::SiteRemoveMain)),
        _ => None,
    };
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::SiteDetailsTitle), crate::web::ui::PageHead::lead(ui.t(Text::SiteDetailsIntro))))
        @if let Some(message) = message { (message) }

        // One name, set in Branding, and one line about the address (#201,
        // 2026-11-23: one name).
        dl.site-facts {
            dt { (ui.t(Text::SiteNameFieldLabel)) }
            dd {
                (site.name)
                (' ')
                a href=(ADMIN_BRANDING) { (ui.t(Text::SiteNameChangeLink)) }
            }
            dt { (ui.t(Text::SiteDomainHeading)) }
            dd {
                @if site.domain.is_empty() {
                    (ui.t(Text::SiteDomainNone))
                    (' ')
                    a href=(ADMIN_CADDY) { (ui.t(Text::SiteDomainChooseLink)) }
                } @else {
                    code { (site.domain) }
                    (' ')
                    @if site.is_main() {
                        span.status-light.status-up { (ui.t(Text::SiteMainWord)) }
                        (' ')
                        a href=(ADMIN_CADDY) { (ui.t(Text::SiteDomainChangeLink)) }
                    } @else if live {
                        span.status-light.status-up { (ui.t(Text::SiteLiveWord)) }
                    } @else {
                        span.status-light { (ui.t(Text::SiteNotLiveWord)) }
                    }
                }
            }
        }
        @if !site.is_main() {
            p.hint { (ui.t(Text::SiteDomainOwnNote)) }
            @if !live {
                p { (ui.t(Text::SiteNotLiveBody)) }
            }
        }

        @if !site.is_main() {
            (crate::web::ui::section(&ui, "remove-heading", Text::SiteRemoveHeading, Some(html! { (ui.t(Text::SiteRemoveHint)) }), html! {
                p { a href=(ADMIN_HUB_SITE_REMOVE) { (ui.t(Text::SiteRemoveLink)) } }
            }))
        }
    };
    page(&ui, Text::SiteDetailsTitle, !problems.is_empty(), main)
}

fn name_problem(refused: &NameRefused) -> Text {
    match refused {
        NameRefused::Empty => Text::SiteNameEmpty,
        NameRefused::TooLong => Text::HubSiteNameTooLong { max: NAME_MAX },
        NameRefused::Taken => Text::SiteNameTaken,
    }
}

/// `POST /admin/site`: renames the site being edited.
pub async fn rename(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let typed = answer(&answers, "name").to_string();
    let outcome = context
        .state
        .hub_sites()
        .rename(&who, context.site(), &typed, context.from, now())
        .await;
    match outcome {
        Err(error) => server_error(error),
        Ok(Ok(true)) => redirect(&[ADMIN_HUB_SITE, "?notice=renamed"].concat()),
        Ok(Ok(false)) => redirect(ADMIN_HOME),
        Ok(Err(refused)) => {
            let problem = Problem {
                field: "name",
                text: name_problem(&refused),
            };
            render_details(&context, &[problem], None).await
        }
    }
}

// ----- adding ---------------------------------------------------------------

#[derive(Default)]
struct Typed {
    name: String,
    domain: String,
}

/// What the form says about Cloudflare: the zone it manages, when it is
/// connected. Another site's domain gets a record in its own zone when the
/// token reaches it (step 48e), after the usual agreeing to new names.
async fn cloudflare_zone(context: &Context) -> Option<String> {
    let stored = context.state.db.read(crate::cloudflare::load).await.ok()?;
    stored.token.as_ref()?;
    Some(stored.zone_name.unwrap_or_default())
}

/// An app entry sitting on the address that was typed, offered to be taken over.
struct Offer {
    address: String,
    entry: crate::hub_site::AppEntry,
    /// The gate shuts the address the moment the entry goes (see
    /// [`super::admin_apps::shut_at_once`]).
    shut: bool,
}

/// `GET /admin/sites/new`.
pub async fn new_form(_who: AdminSession, context: Context) -> Response {
    render_new(&context, &Typed::default(), &[], None).await
}

/// The entry to offer for taking over, when an app entry at the typed address
/// is the only thing in the way.
async fn offer_for(context: &Context, typed: &Typed, refused: &AddRefused) -> Option<Offer> {
    if !crate::hub_site::only_an_app_is_in_the_way(refused) {
        return None;
    }
    let address = crate::caddy::check_domain(&typed.domain).ok()?;
    let entry = context
        .state
        .hub_sites()
        .app_entry_at(&address)
        .await
        .ok()
        .flatten()?;
    let shut = super::admin_apps::shut_at_once(context, entry.id).await;
    Some(Offer {
        address,
        entry,
        shut,
    })
}

async fn render_new(
    context: &Context,
    typed: &Typed,
    problems: &[Problem],
    offer: Option<&Offer>,
) -> Response {
    let zone = cloudflare_zone(context).await;
    let ui = Ui::current();
    let domain_hint = if zone.is_some() {
        Text::SiteNewDomainHintBare
    } else {
        Text::SiteNewDomainHint
    };
    let main = html! {
        (problem_list(&ui, problems))
        h1 { (ui.t(Text::SiteNewTitle)) }
        p { (ui.t(Text::SiteNewIntro)) }
        form method="post" action=(ADMIN_HUB_SITE_NEW) novalidate {
            // The boxes and their own button stay together in one block (a
            // form on a settings page flows in columns, and the button
            // used to land under the DNS card instead, #577).
            div.site-new-fields {
                (text_field_hinted(&ui, &TextField {
                    name: "name",
                    label: Text::SiteNameFieldLabel,
                    hint: None,
                    value: &typed.name,
                    problem: crate::web::pages::common::problem_for(problems, "name"),
                    autocomplete: "off",
                    input: InputKind::Text,
                }, Some(ui.t(Text::SiteNameFieldHint { max: NAME_MAX }).into_owned())))
                (text_field(&ui, &TextField {
                    name: "domain",
                    label: Text::SiteNewDomainLabel,
                    hint: Some(domain_hint),
                    value: &typed.domain,
                    problem: crate::web::pages::common::problem_for(problems, "domain"),
                    autocomplete: "off",
                    input: InputKind::Username,
                }))
                (submit_button(&ui, Text::SiteNewButton))
            }
            @if let Some(zone) = &zone {
                section.notice.notice-important aria-labelledby="site-dns-heading" {
                    h2 #site-dns-heading { (ui.t(Text::SiteNewDnsHeading)) }
                    p { (ui.t(Text::SiteNewDnsLead)) }
                    (crate::web::ui::how(&ui, html! { (ui.t_with(Text::SiteNewDnsBody, zone)) }))
                }
            }
        }
        // The one thing in the way is an app entry: ask first, then remove it
        // and add the site in one step (its own form, with the password again).
        @if let Some(offer) = offer {
            section.notice.notice-important aria-labelledby="site-takeover-heading" {
                h2 #site-takeover-heading { (ui.t_with(Text::SiteTakeOverHeading, &offer.address)) }
                p { (ui.t_with(Text::SiteTakeOverBody, &offer.entry.name)) }
                @if offer.entry.restricted {
                    p { (ui.t(Text::SiteTakeOverRestricted)) }
                }
                p { (ui.t(if offer.shut { Text::SiteTakeOverNextProtected } else { Text::SiteTakeOverNext })) }
                form method="post" action=(ADMIN_HUB_SITE_TAKE_OVER) novalidate {
                    (hidden_field("name", &typed.name))
                    (hidden_field("domain", &typed.domain))
                    (hidden_field("entry", &offer.entry.id.to_string()))
                    (danger_button(&ui, Text::SiteTakeOverButton))
                }
            }
        }
        p { a href=(ADMIN_HOME) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::SiteNewTitle, !problems.is_empty(), main)
}

fn domain_problem(problem: &DomainProblem) -> Text {
    match problem {
        DomainProblem::Bad(DomainRefused::HomeName) => Text::CaddyDomainHomeName,
        DomainProblem::Bad(DomainRefused::NotAName(AddressRefused::Empty)) => {
            Text::CaddyDomainMissing
        }
        DomainProblem::Bad(DomainRefused::NotAName(AddressRefused::NeedsDot)) => {
            Text::CaddyDomainNeedsDot
        }
        DomainProblem::Bad(DomainRefused::NotAName(AddressRefused::OnlyNumbers)) => {
            Text::CaddyDomainNumbers
        }
        DomainProblem::Bad(_) => Text::CaddyDomainBadCharacters,
        DomainProblem::InUse(InUse::Website) => Text::SiteDomainWebsite,
        DomainProblem::InUse(InUse::App) => Text::SiteDomainApp,
        DomainProblem::InUse(InUse::Bottleship) => Text::SiteDomainBottleship,
        DomainProblem::SubdomainOfASite => Text::SiteDomainSubdomain,
    }
}

fn problems_of(refused: &AddRefused) -> Vec<Problem> {
    let mut problems = Vec::new();
    if let Some(name) = &refused.name {
        problems.push(Problem {
            field: "name",
            text: name_problem(name),
        });
    }
    if let Some(domain) = &refused.domain {
        problems.push(Problem {
            field: "domain",
            text: domain_problem(domain),
        });
    }
    if refused.too_many {
        problems.push(Problem {
            field: "name",
            text: Text::SiteTooMany {
                max: crate::hub_site::MAX_SITES,
            },
        });
    }
    problems
}

/// `POST /admin/sites/new`: asks for the password again ("Confirm it's
/// you"), like the other changes that touch what Caddy serves.
pub async fn add(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let typed = Typed {
        name: answer(&answers, "name").to_string(),
        domain: answer(&answers, "domain").trim().to_string(),
    };
    let outcome = context
        .state
        .hub_sites()
        .add(&who, &typed.name, &typed.domain, context.from, now())
        .await;
    match outcome {
        Err(error) => server_error(error),
        Ok(Ok(id)) => redirect(
            &[
                ADMIN_HUB_SITE,
                "?site=",
                &id.get().to_string(),
                "&notice=added",
            ]
            .concat(),
        ),
        Ok(Err(refused)) => {
            let offer = offer_for(&context, &typed, &refused).await;
            render_new(&context, &typed, &problems_of(&refused), offer.as_ref()).await
        }
    }
}

/// `POST /admin/sites/new/take-over`: the admin agreed to remove the app
/// entry at the new site's address. It asks for the password again and needs
/// two-factor, since removing an app entry changes what Caddy serves.
pub async fn take_over(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let who = who.as_admin();
    let Posted { context, answers } = posted;
    let typed = Typed {
        name: answer(&answers, "name").to_string(),
        domain: answer(&answers, "domain").trim().to_string(),
    };
    let outcome = context
        .state
        .hub_sites()
        .add_taking_over(
            &who,
            &typed.name,
            &typed.domain,
            answer(&answers, "entry").parse().unwrap_or(0),
            context.from,
            now(),
        )
        .await;
    match outcome {
        Err(error) => server_error(error),
        Ok(Ok(id)) => redirect(
            &[
                ADMIN_HUB_SITE,
                "?site=",
                &id.get().to_string(),
                "&notice=added",
            ]
            .concat(),
        ),
        Ok(Err(refused)) => {
            let offer = offer_for(&context, &typed, &refused).await;
            render_new(&context, &typed, &problems_of(&refused), offer.as_ref()).await
        }
    }
}

// ----- removing -------------------------------------------------------------

/// `GET /admin/site/remove`: lists what goes with the site, and asks first.
pub async fn confirm_remove(_who: AdminSession, context: Context) -> Response {
    let site = match site_of(&context).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(ADMIN_HOME),
        Ok(Some(site)) => site,
    };
    if site.is_main() {
        return redirect(&[ADMIN_HUB_SITE, "?notice=main"].concat());
    }
    let counts = match context.state.hub_sites().counts(site.id).await {
        Err(error) => return server_error(error),
        Ok(counts) => counts,
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::SiteRemoveTitle)) }
        p { (ui.t_with(Text::SiteRemoveIntro, &site.name)) }
        ul {
            li { (ui.t(Text::SiteRemovesPages { count: counts.pages })) }
            li { (ui.t(Text::SiteRemovesDashboards { count: counts.dashboards })) }
            li { (ui.t(Text::SiteRemovesWebsites { count: counts.websites })) }
            li { (ui.t(Text::SiteRemovesApps { count: counts.apps })) }
            li { (ui.t(Text::SiteRemovesMessages { count: counts.messages })) }
            li { (ui.t(Text::SiteRemovesRest)) }
        }
        p { (ui.t(Text::SiteRemoveBody)) }
        p { a href=(ADMIN_BACKUPS) { (ui.t(Text::SiteRemoveBackupLink)) } }
        form method="post" action=(ADMIN_HUB_SITE_REMOVE) {
            (danger_button(&ui, Text::SiteRemoveButton))
        }
        p { a href=(ADMIN_HUB_SITE) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::SiteRemoveTitle, false, main)
}

/// `POST /admin/site/remove`: "Confirm it's you", then everything of the
/// site goes in one step. The main site can't be removed.
pub async fn remove(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    // Removing a site removes its apps too, so it takes two-factor, as
    // deleting an app does.
    let who = who.as_admin();
    let Posted { context, .. } = posted;
    let site = context.site();
    if site == HubSiteId::MAIN {
        return redirect(&[ADMIN_HUB_SITE, "?notice=main"].concat());
    }
    match context
        .state
        .sites()
        .remove_hub_site(&who, site, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        // Gone already: the same ending. The main site is the one left to look at.
        Ok(_) => redirect(&[ADMIN_HUB_SITE, "?site=1&notice=removed"].concat()),
    }
}

// ----- folding --------------------------------------------------------------

/// `POST /admin/sites/fold`: remembers that this admin opened or folded a
/// site's group in the menu. Sent by `shell.js`; with no script a group
/// still opens and shuts, it just isn't remembered.
pub async fn fold(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(site) = answer(&answers, "site").parse::<i64>() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let open = answer(&answers, "open") == "1";
    match context
        .state
        .hub_sites()
        .set_fold(who.account_id().get(), HubSiteId(site), open)
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
    }
}
