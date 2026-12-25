//! The admin home (roadmap steps 4 and 6): who is signed in, a nudge to turn
//! on two-factor, and the way into each part of the admin backend (f09).

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, SecondStep};
use crate::web::Context;
use crate::web::pages::common::{
    ADMIN_ALERTS_DISMISS, ADMIN_HOME, ADMIN_UPDATES_HIDE, SIGN_IN, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{NEW_TAB_REL, Ui, page, secondary_button};

/// One line of the "things to look at" box on the Settings home: what it is,
/// the way on, and the rest folded under it.
pub(super) fn look_line(
    ui: &Ui,
    id: Option<&str>,
    what: Markup,
    way_on: Markup,
    more: Option<Markup>,
) -> Markup {
    html! {
        li id=[id] {
            span.look-what { (what) }
            div.look-acts { (way_on) }
            @if let Some(more) = more {
                details {
                    summary { (ui.t(Text::LookAtMore)) }
                    (more)
                }
            }
        }
    }
}

/// People asking an admin for a new password (E3): shown on the admin home
/// and the Users page until dismissed or the password is reset.
pub fn alerts_section(ui: &Ui, alerts: &[crate::auth::AdminAlert]) -> Markup {
    html! {
        @if !alerts.is_empty() {
            h2 #alerts-heading { (ui.t(Text::AlertsHeading)) }
            ul {
                @for alert in alerts {
                    @let when = crate::web::clock::Moment::in_zone(alert.raised_at, &ui.time_zone);
                    li {
                        p {
                            strong { (alert.username) }
                        }
                        (crate::web::ui::labelled_value(ui, Text::AlertAskedAtLabel, &when.shown))
                        @if let Some(address) = &alert.address {
                            (crate::web::ui::labelled_value(ui, Text::AlertFromLabel, address))
                        }
                        @if alert.for_owner {
                            p { (ui.t(Text::AlertOwnerAdvice)) }
                        } @else {
                            p {
                                a href=(format!("/admin/users/password?id={}", alert.account.get())) {
                                    (ui.t(Text::NewPasswordLink))
                                }
                            }
                        }
                        (crate::web::pages::common::button_with_value(ui, ADMIN_ALERTS_DISMISS, "id", &alert.id.to_string(), Text::DismissAlertButton, None))
                    }
                }
            }
        }
    }
}

/// A group's heading on the Settings start page: a site's name (with its
/// address and state when there are several), or a group's name.
struct GroupHeading {
    title: String,
    sub: Option<String>,
}

/// One link on the Settings start page.
struct SettingLink {
    href: String,
    text: Text,
    picture: &'static str,
    hint: Option<Text>,
}

/// Every settings page in its group, as the menu has them, keeping only
/// those whose name or line holds `words` (any case), and only groups with
/// something left.
fn settings_groups(ui: &Ui, words: &str) -> Vec<(GroupHeading, Vec<SettingLink>)> {
    use crate::web::pages::common::{ADMIN_NAV, SITE_NAV, setting_hint, shown};
    let wanted = words.to_lowercase();
    // A very short search ("ai") must be a whole word, so it doesn't find
    // every "mail" and "main".
    let short = wanted.chars().count() < 3;
    let has = |haystack: &str| {
        if short {
            haystack
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word == wanted)
        } else {
            haystack.contains(&wanted)
        }
    };
    let keeps = |text: Text| {
        wanted.is_empty()
            || has(&ui.t(text).to_lowercase())
            || setting_hint(text).is_some_and(|hint| has(&ui.t(hint).to_lowercase()))
            || crate::web::settings_words::extra_words(text).is_some_and(|words| {
                words.split(',').any(|word| {
                    // A very short search ("ai") must be a whole word, so it
                    // doesn't find every "mail" and "main".
                    if wanted.chars().count() < 3 {
                        word == wanted
                    } else {
                        word.contains(&wanted)
                    }
                })
            })
    };
    let link = |href: String, text: Text, picture: &'static str| SettingLink {
        href,
        text,
        picture,
        hint: setting_hint(text),
    };
    let several = ui.shell.several_sites();
    let mut groups = Vec::new();
    for site in ui.shell.sites.iter() {
        let sub = several.then(|| {
            let state = ui.t(if site.main {
                Text::SiteMainWord
            } else if site.live {
                Text::SiteLiveWord
            } else {
                Text::SiteNotLiveWord
            });
            if site.domain.is_empty() {
                state.to_string()
            } else {
                [&*site.domain, &*ui.t(Text::SiteDotSeparator), &*state].concat()
            }
        });
        let links: Vec<SettingLink> = SITE_NAV
            .iter()
            .filter(|(_, text, _)| keeps(*text))
            .map(|(path, text, picture)| {
                let href = if several {
                    crate::web::site_scope::with_site(path, site.id)
                } else {
                    (*path).to_string()
                };
                link(href, *text, picture)
            })
            .collect();
        if !links.is_empty() {
            groups.push((
                GroupHeading {
                    title: site.name.to_string(),
                    sub,
                },
                links,
            ));
        }
    }
    for (group, links) in ADMIN_NAV {
        let links: Vec<SettingLink> = links
            .iter()
            .filter(|(path, text, _)| {
                shown(&ui.shell.features, &ui.shell.ghostship, path) && keeps(*text)
            })
            .map(|(path, text, picture)| link((*path).to_string(), *text, picture))
            .collect();
        if !links.is_empty() {
            groups.push((
                GroupHeading {
                    title: ui.t(*group).to_string(),
                    sub: None,
                },
                links,
            ));
        }
    }
    groups
}

/// `POST /admin/alerts/dismiss`.
pub async fn dismiss_alert(who: AdminSession, posted: crate::web::Posted) -> Response {
    let crate::web::Posted { context, answers } = posted;
    let Ok(id) = crate::web::pages::common::answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_HOME);
    };
    match context
        .state
        .auth
        .dismiss_alert(&who, id, context.from, crate::web::now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect(ADMIN_HOME),
    }
}

/// `GET /admin`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let ui = Ui::current();
    let summary = match context.state.auth.account_summary(&who.as_member()).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(SIGN_IN),
        Ok(Some(summary)) => summary,
    };
    // Private websites send visitors to Bottleship's own address to sign in, so
    // remember the one the admin is using (see `Auth::bottleship_address`).
    if let Some(host) = context.host.as_deref()
        && let Err(error) = context
            .state
            .auth
            .remember_bottleship_address(&who, host)
            .await
    {
        return server_error(error);
    }

    let alerts = match context.state.auth.alerts(&who, crate::web::now()).await {
        Err(error) => return server_error(error),
        Ok(alerts) => alerts,
    };
    // A newer Bottleship is out (f05). Only admins are told; a failed check is
    // never shown here (the Settings page says how the last one went).
    let update = match context.state.updates.notice().await {
        Ok(update) => update,
        Err(error) => {
            crate::web::log_problem(&error);
            None
        }
    };
    // Requests that tried to get around Caddy (step 28). A failed read is
    // logged, never in the way of the overview.
    let edge_events = match context.state.caddy.edge_events().await {
        Ok(events) => events,
        Err(error) => {
            crate::web::log_problem(&error);
            Vec::new()
        }
    };
    let self_test = match context.state.caddy.self_test_report().await {
        Ok(report) => report,
        Err(error) => {
            crate::web::log_problem(&error);
            None
        }
    };
    // #497: in home-network mode, every visitor seeming to come from one
    // container gateway means home can't be told from the internet.
    let masked = matches!(
        context.state.auth.exposure().await,
        Ok(crate::auth::Exposure::HomeNetworkOnly)
    ) && context.state.caddy.addresses_look_masked();
    // Marking warnings seen is the Admin's, like the rest of the proxy page.
    let owner = crate::web::pages::common::is_owner(&context, who.account_id()).await;
    let words = context
        .query
        .get("q")
        .unwrap_or_default()
        .trim()
        .chars()
        .take(60)
        .collect::<String>();
    let groups = settings_groups(&ui, &words);
    // Online with "Admin pages from home only" off: suggest it (#498, row 5).
    // A failed read just leaves the suggestion out.
    let suggest_home_only = matches!(
        context.state.auth.exposure().await,
        Ok(crate::auth::Exposure::Online)
    ) && matches!(
        context.state.caddy.gate_settings().await,
        Ok(gate) if !gate.admin_home_only
    );
    // What is worth a look, a line each with its way on; the whole story
    // folds out under it (2026-12-24: the notices filled the first screen).
    let mut look_at: Vec<Markup> = [
        crate::web::pages::admin_edge::self_test_line(&ui, self_test.as_ref()),
        crate::web::pages::admin_edge::masked_addresses_line(&ui, masked),
        crate::web::pages::admin_edge::overview_line(&ui, &edge_events, owner),
    ]
    .into_iter()
    .flatten()
    .collect();
    if matches!(summary.second_step, SecondStep::NotSetUp) {
        let address = crate::web::pages::common::set_up_two_factor(&ui.came_from);
        look_at.push(look_line(
            &ui,
            None,
            html! { (ui.t(Text::LookAtNoSecondStep)) },
            html! { a href=(address) { (ui.t(Text::SetUpTwoFactorLink)) } },
            Some(html! { p { (ui.t(Text::SecondStepOffNotice)) } }),
        ));
    }
    if summary.role == crate::auth::Role::Admin && summary.second_step_ways == 1 {
        look_at.push(look_line(
            &ui,
            None,
            html! { (ui.t(Text::LookAtOneWay)) },
            html! { a href="/account#passkeys" { (ui.t(Text::PasskeyAddButton)) } },
            Some(html! { p { (ui.t(Text::OneSecondStepWayNotice)) } }),
        ));
    }
    if context.state.auth.second_step_rule() == crate::auth::SecondStepRule::NotAtHome {
        look_at.push(look_line(
            &ui,
            None,
            html! { (ui.t(Text::LookAtNotAtHome)) },
            html! {},
            Some(html! { p { (ui.t(Text::SecondStepRuleNotAtHomeNotice)) } }),
        ));
    }
    if suggest_home_only {
        look_at.push(look_line(
            &ui,
            Some("admin-home-only-suggestion"),
            html! { (ui.t(Text::LookAtHomeOnly)) },
            html! {
                a href="/admin/caddy?tab=home#admin-home-only-heading" { (ui.t(Text::AdminHomeOnlySuggestionLink)) }
            },
            Some(html! { p { (ui.t(Text::AdminHomeOnlySuggestion)) } }),
        ));
    }
    if let Some(update) = &update {
        look_at.push(look_line(
            &ui,
            Some("update-notice"),
            html! { (ui.t_with(Text::UpdateIsOut, &update.tag)) (' ') (ui.t_with(Text::UpdateYouRun, crate::VERSION)) },
            html! {
                @if let Some(url) = &update.url {
                    a href=(url) rel=(NEW_TAB_REL) { (ui.t(Text::UpdateNotesLink)) }
                }
                form method="post" action=(ADMIN_UPDATES_HIDE) {
                    (secondary_button(&ui, Text::UpdateHideButton, None))
                }
            },
            Some(html! { p { (ui.t(Text::UpdateHow)) } }),
        ));
    }
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::AdminHomeTitle), crate::web::ui::PageHead::lead(ui.t(Text::AdminHomeIntro))))
        @if words.is_empty() {
            div.signed-in-line {
                span { (ui.t_with(Text::SignedInAsLine, &summary.username)) }
                @if matches!(summary.second_step, SecondStep::SetUp) {
                    span { (ui.t(Text::SecondStepOnShort)) }
                }
                span { (ui.t(Text::RunningVersionLabel)) (' ') (crate::exact_version()) }
                (crate::web::ui::donate_button(&ui, crate::web::ui::DONATE_ADDRESS))
            }
        }
        // First, so it is found at once (review 2026-12-14). While looking
        // for something, only what was found is shown.
        form.settings-find method="get" action=(ADMIN_HOME) role="search" {
            div.field {
                label.label for="settings-q" { (ui.t(Text::SettingsFindLabel)) }
                input.text-input type="search" #settings-q name="q" value=(words) maxlength="60";
            }
            (crate::web::ui::submit_button(&ui, Text::SettingsFindButton))
        }
        @if words.is_empty() {
        @if !look_at.is_empty() {
            section.notice.notice-important.look-at aria-labelledby="look-at-heading" {
                h2 #look-at-heading { (ui.t(Text::LookAtHeading { count: look_at.len() })) }
                ul {
                    @for line in &look_at { (line) }
                }
            }
        }
        (alerts_section(&ui, &alerts))
        }
        // Every settings page, by group, each saying what it holds, with a
        // search over the names and those lines (design critique
        // 2026-11-28: 34 links in a column and nowhere to start). The
        // search is a plain form, so it works without JavaScript.
        section.admin-sections aria-labelledby="admin-sections-heading" {
            h2 #admin-sections-heading { (ui.t(Text::AdminSectionsHeading)) }
            @if groups.is_empty() {
                p { (ui.t(Text::SettingsFindNone)) }
            }
            div.admin-groups {
                @for (heading, links) in &groups {
                    section.admin-group {
                        h3 {
                            (heading.title)
                            @if let Some(sub) = &heading.sub { span.site-sub { (sub) } }
                        }
                        ul {
                            @for link in links {
                                li {
                                    a href=(link.href) {
                                        (crate::web::shell::icon(link.picture))
                                        span.setting-name {
                                            (crate::web::shell::link_words(&ui, link.text))
                                            (crate::web::shell::unread_badge(&ui, &link.href))
                                        }
                                        @if let Some(hint) = link.hint {
                                            span.setting-hint { (ui.t(hint)) }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    page(&ui, Text::AdminHomeTitle, false, main)
}

/// A table that scrolls sideways inside its own box on a narrow screen. The
/// box can be reached with Tab (so keyboard users can scroll it too), and is
/// named by the heading `labelled_by` so screen readers say what it holds.
pub fn table_box(labelled_by: &str, table: Markup) -> Markup {
    html! {
        div.table-wrap tabindex="0" role="region" aria-labelledby=(labelled_by) {
            (table)
        }
    }
}
