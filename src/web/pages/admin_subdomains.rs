//! Pages, Subdomains tab (2026-11-20): every subdomain in one list, and
//! one way to add one.
//!
//! A subdomain shows either an app running on the server (Bottleship's sign-in
//! in front of it, see [`super::admin_apps`]) or a website that was uploaded
//! (see [`super::admin_sites`]). To the people visiting them both are pages,
//! so both are set up here. Adding one first asks which it is, then shows that
//! kind's form; it works without JavaScript.

use axum::response::Response;
use maud::{Markup, html};

use crate::access::Access;
use crate::auth::{AdminSession, AuthError, Exposure, Session, TwoStepAdminSession};
use crate::cloudflare::{self, Mode};
use crate::web::Context;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_sites::access_short;
use crate::web::pages::common::{
    ADMIN_APP, ADMIN_CADDY, ADMIN_CLOUDFLARE, ADMIN_PAGES, ADMIN_SIDEBAR, ADMIN_SITE,
    ADMIN_SITE_HIDDEN, ADMIN_SITE_MOVE, ADMIN_SUBDOMAIN_NEW, ADMIN_SUBDOMAINS, redirect,
    server_error, site_url,
};
use crate::web::text::Text;
use crate::web::ui::{
    NoticeKind, Ui, hidden_field, notice, page, screen_reader_context, secondary_button,
    submit_button, tabs,
};

/// The tabs at the top of Pages: Bottleship's own pages, subdomains, and the
/// menu. `current` is the tab being shown.
pub fn pages_tabs(ui: &Ui, current: &str) -> Markup {
    tabs(
        ui,
        Text::PagesTabsLabel,
        &[
            (ADMIN_PAGES, Text::PagesTabPages),
            (ADMIN_SUBDOMAINS, Text::PagesTabSubdomains),
            (ADMIN_SIDEBAR, Text::PagesTabMenu),
        ],
        current,
    )
}

/// What a new subdomain shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    App,
    Website,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Website => "website",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "app" => Some(Self::App),
            "website" => Some(Self::Website),
            _ => None,
        }
    }
}

/// The address a subdomain gets from what was typed: a name on its own
/// (`sonarr`) becomes `sonarr.<domain>` once Bottleship has a domain; a whole
/// address is kept as typed. The checks on the address come afterwards.
pub fn full_address(typed: &str, domain: Option<&str>) -> String {
    let typed = typed.trim();
    match domain {
        Some(domain) if !typed.is_empty() && !typed.contains('.') && !domain.is_empty() => {
            format!("{typed}.{domain}")
        }
        _ => typed.to_string(),
    }
}

/// Bottleship's own domain, when one is set (Server → Proxy).
pub async fn domain(context: &Context) -> Result<Option<String>, AuthError> {
    Ok(context.state.caddy.gate_settings().await?.domain)
}

/// The hint under the address field, naming the domain when there is one.
pub fn address_hint(ui: &Ui, domain: Option<&str>) -> String {
    match domain {
        Some(domain) => ui.t_with(Text::SubdomainAddressHint, domain),
        None => ui.t(Text::SubdomainAddressHintNoDomain).into_owned(),
    }
}

/// Whether Cloudflare is connected (a tunnel or direct), so the add form can
/// offer to make the DNS record.
pub async fn cloudflare_on(context: &Context) -> Result<bool, AuthError> {
    let stored = context
        .state
        .db
        .read(cloudflare::load)
        .await
        .map_err(AuthError::Db)?;
    Ok(stored.mode != Mode::Off)
}

/// The "make its DNS record at Cloudflare" box on the add forms. Only the
/// Admin signed in with two-factor may publish a name (as on the Cloudflare
/// page: it is the Admin's account, #177), so anyone else is told how
/// instead.
pub fn cloudflare_box(ui: &Ui, context: &Context, on: bool, owner: bool) -> Markup {
    let two_step = matches!(context.session, Some(Session::TwoStepAdmin(_)));
    html! {
        @if on && two_step && owner {
            div.choice {
                input type="checkbox" id="cloudflare" name="cloudflare" value="1" checked;
                label for="cloudflare" { (ui.t(Text::SubdomainCloudflareLabel)) }
            }
        } @else if on && !owner {
            p.hint { (ui.t(Text::SubdomainCloudflareAdminOnly)) }
        } @else if on {
            p.hint { (ui.t(Text::SubdomainCloudflareNeedsTwoStep)) }
        }
    }
}

/// Approves `address` for publishing at Cloudflare when the admin ticked the
/// box. Decided by Claude, 2026-11-20: ticking the box on the form is the
/// admin agreeing to publish that one name, so no second password prompt
/// (the Cloudflare page still asks before publishing names in bulk), because
/// The owner wants the add form to make the record. Two-step admins only.
pub async fn publish_if_asked(
    context: &Context,
    who: &TwoStepAdminSession,
    ticked: bool,
    address: &str,
) -> Result<(), AuthError> {
    // Only the Admin publishes with the Admin's Cloudflare account (#177);
    // a Co-Admin's name waits on the Cloudflare page for the Admin.
    if !ticked
        || !cloudflare_on(context).await?
        || !super::common::is_owner(context, who.account_id()).await
    {
        return Ok(());
    }
    super::admin_cloudflare::publish_one(context, who, address).await
}

/// `GET /admin/pages/subdomains`: every subdomain, and the first step of
/// adding one.
pub async fn list(who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("site_deleted") => Some((NoticeKind::Done, Text::SiteDeletedNotice)),
        Some("site_gone") => Some((NoticeKind::Important, Text::SiteGoneNotice)),
        Some("app_saved") => Some((NoticeKind::Done, Text::AppSavedNotice)),
        Some("app_deleted") => Some((NoticeKind::Done, Text::AppDeletedNotice)),
        Some("app_gone") => Some((NoticeKind::Important, Text::SiteGoneNotice)),
        _ => None,
    };
    let state = &context.state;
    let (sites, apps) = match (
        state
            .sites()
            .in_hub_site(crate::web::ui::Ui::chosen_site())
            .list(&who)
            .await,
        state
            .apps()
            .in_site(crate::web::ui::Ui::chosen_site())
            .list()
            .await,
    ) {
        (Ok(sites), Ok(apps)) => (sites, apps),
        (Err(error), _) | (_, Err(error)) => return server_error(error),
    };
    let mut links = Vec::with_capacity(sites.len());
    for site in &sites {
        links.push(site_url(&context, &site.address).await);
    }
    let reading = state.caddy.look().await.caddyfile.ok();
    // Each thing wrong with an app's block in Caddy is a word or two in its
    // row, and explained once under the table.
    let mut wrong: Vec<(Text, Text)> = Vec::new();
    for app in &apps {
        if let Some(problem) = super::admin_apps::caddy_problem(app, reading.as_ref())
            && !wrong.contains(&problem)
        {
            wrong.push(problem);
        }
    }
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::SubdomainsTitle)) }
        (pages_tabs(&ui, ADMIN_SUBDOMAINS))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        p { (ui.t(Text::SubdomainsIntro)) }
        h2 #subdomains-heading { (ui.t(Text::SubdomainsListHeading)) }
        @if sites.is_empty() && apps.is_empty() {
            p { (ui.t(Text::NoSitesYet)) }
        } @else {
            (table_box("subdomains-heading", html! {
                table.users.ordered.subdomain-rows {
                    thead {
                        tr {
                            (super::row_order::heading(&ui))
                            th scope="col" { (ui.t(Text::ColumnAddress)) }
                            th scope="col" { (ui.t(Text::ColumnShowing)) }
                            th scope="col" { (ui.t(Text::ColumnWhoCanOpen)) }
                            th scope="col" { (ui.t(Text::ColumnMenu)) }
                            th scope="col" { span.visually-hidden { (ui.t(Text::ManageSiteLink)) } }
                        }
                    }
                    tbody {
                        @for app in &apps {
                            tr {
                                // Apps have no order of their own here; the
                                // Menu tab has it.
                                td.order-cell {}
                                th scope="row" {
                                    (app.name) (' ')
                                    small { code { (app.address) } }
                                }
                                td.cell-wrap {
                                    (ui.t(Text::SubdomainShowsApp))
                                    br;
                                    @match super::admin_apps::caddy_problem(app, reading.as_ref()) {
                                        Some((short, _)) => strong.address-clash { (ui.t(short)) },
                                        None => small { (super::admin_apps::caddy_status(&ui, app, reading.as_ref())) },
                                    }
                                }
                                td {
                                    (ui.t(access_short(&app.access)))
                                    @if app.access == Access::Everyone {
                                        br; strong.open-marker { (ui.t(Text::OpenAppMarker)) }
                                    }
                                    @if app.home_only { br; (ui.t(Text::HomeOnlyShort)) }
                                    @if app.api_key_hash.is_some() { br; (ui.t(Text::ApiKeyShort)) }
                                }
                                td { a href=(ADMIN_SIDEBAR) { (ui.t(Text::SubdomainMenuTabLink)) } }
                                td.users-actions {
                                    a.button.button-secondary href=(format!("{}?id={}", ADMIN_APP, app.id.get())) {
                                        (ui.t(Text::ManageSiteLink))
                                        (screen_reader_context(&ui, Text::ForName, &app.name))
                                    }
                                }
                            }
                        }
                        @for (index, (site, link)) in sites.iter().zip(&links).enumerate() {
                            tr {
                                (super::row_order::cell(&ui, &super::row_order::Place {
                                    action: ADMIN_SITE_MOVE,
                                    id: &site.id.get().to_string(),
                                    also: None,
                                    name: &site.address,
                                    first: index == 0,
                                    last: index + 1 == sites.len(),
                                }))
                                th scope="row" {
                                    a href=(link) { (site.address) }
                                    @if site.bottleships_own {
                                        br; strong.address-clash { (ui.t(Text::SiteAddressIsBottleshipsBadge)) }
                                    }
                                }
                                td {
                                    (ui.t(Text::SubdomainShowsWebsite))
                                    @if let Some(live) = site.live_version() {
                                        br; small { (ui.t(Text::VersionNumber { number: live.number })) }
                                    }
                                }
                                td { (ui.t(access_short(&site.access))) }
                                td {
                                    @if site.hidden {
                                        (ui.t(Text::HiddenFromMenuShort))
                                    } @else {
                                        (ui.t(Text::InMenuShort))
                                    }
                                }
                                td.users-actions {
                                    @if site.hidden {
                                        (site_button(&ui, ADMIN_SITE_HIDDEN, site, ("hidden", "0"), Text::ShowInMenuButton))
                                    } @else {
                                        (site_button(&ui, ADMIN_SITE_HIDDEN, site, ("hidden", "1"), Text::HideFromMenuButton))
                                    }
                                    (' ')
                                    a.button.button-secondary href=(format!("{}?id={}", ADMIN_SITE, site.id.get())) {
                                        (ui.t(Text::ManageSiteLink))
                                        (screen_reader_context(&ui, Text::ManageSiteContext, &site.address))
                                    }
                                }
                            }
                        }
                    }
                }
            }))
            (super::row_order::script(&ui))
        }
        @if !wrong.is_empty() {
            dl.row-problems {
                @for (short, full) in &wrong {
                    dt { strong.address-clash { (ui.t(*short)) } }
                    dd { (ui.t(*full)) }
                }
            }
        }
        @if !apps.is_empty() {
            p { (ui.t(Text::AppGateLineIntro)) }
            pre.config-text tabindex="0" { code { (crate::caddy::GATE_IMPORT_LINE) } }
        }

        h2 #add-subdomain { (ui.t(Text::AddSiteHeading)) }
        form method="get" action=(ADMIN_SUBDOMAIN_NEW) {
            fieldset.field {
                legend.label { (ui.t(Text::SubdomainKindLegend)) }
                div.choices {
                    (kind_choice(&ui, Kind::App, Text::SubdomainKindApp, Text::SubdomainKindAppHint, true))
                    (kind_choice(&ui, Kind::Website, Text::SubdomainKindWebsite, Text::SubdomainKindWebsiteHint, false))
                }
            }
            (submit_button(&ui, Text::ContinueButton))
        }
    };
    page(&ui, Text::SubdomainsTitle, false, main)
}

fn kind_choice(ui: &Ui, kind: Kind, label: Text, hint: Text, checked: bool) -> Markup {
    let id = format!("kind-{}", kind.word());
    let hint_id = format!("{id}-hint");
    html! {
        div.choice {
            input type="radio" id=(id) name="kind" value=(kind.word()) checked[checked] aria-describedby=(hint_id);
            label for=(id) {
                (ui.t(label))
                br;
                small #(hint_id) { (ui.t(hint)) }
            }
        }
    }
}

/// A one-click button for a website in the menu column. Screen readers hear
/// which subdomain it is for.
fn site_button(
    ui: &Ui,
    action: &str,
    site: &crate::sites::SiteInfo,
    value: (&'static str, &'static str),
    text: Text,
) -> Markup {
    html! {
        form method="post" action=(action) {
            (hidden_field("id", &site.id.get().to_string()))
            (hidden_field(value.0, value.1))
            (secondary_button(ui, text, Some((Text::ManageSiteContext, &site.address))))
        }
    }
}

/// `GET /admin/pages/subdomains/new?kind=app|website`: the second step, the
/// form for the kind chosen.
pub async fn new(who: AdminSession, context: Context) -> Response {
    match context.query.get("kind").and_then(Kind::from_word) {
        Some(Kind::App) => super::admin_apps::new_form(who, context).await,
        Some(Kind::Website) => super::admin_sites::new_form(who, context).await,
        None => redirect(&[ADMIN_SUBDOMAINS, "#add-subdomain"].concat()),
    }
}

/// The top of either add form: the tabs, the title, and which kind was
/// chosen, with a way back to choose again.
pub fn new_heading(ui: &Ui, kind: Kind) -> Markup {
    let chosen = match kind {
        Kind::App => Text::SubdomainKindApp,
        Kind::Website => Text::SubdomainKindWebsite,
    };
    html! {
        h1 { (ui.t(Text::AddSiteHeading)) }
        (pages_tabs(ui, ""))
        p {
            (ui.t(Text::SubdomainKindChosen)) (' ') strong { (ui.t(chosen)) }
            (' ')
            a href=([ADMIN_SUBDOMAINS, "#add-subdomain"].concat()) { (ui.t(Text::SubdomainKindChange)) }
        }
    }
}

/// What is still to do by hand after adding a subdomain, as steps: the DNS
/// record (unless Cloudflare makes it) and sending the settings to Caddy.
pub async fn steps_left(context: &Context, address: &str, kind: Kind) -> Result<Markup, AuthError> {
    let ui = Ui::current();
    let online = matches!(context.state.auth.exposure().await?, Exposure::Online);
    let name = address.to_ascii_lowercase();
    let (on, published) = context
        .state
        .db
        .read(move |db| {
            let stored = cloudflare::load(db)?;
            Ok((
                stored.mode != Mode::Off,
                cloudflare::approved(db)?.contains(&name),
            ))
        })
        .await
        .map_err(AuthError::Db)?;
    // Caddy serves apps always, and websites once Bottleship is online.
    let send_to_caddy = kind == Kind::App || online;
    Ok(html! {
        section.card aria-labelledby="steps-heading" {
            h2 #steps-heading { (ui.t(Text::SubdomainStepsHeading)) }
            ol {
                li {
                    @if published {
                        (ui.t(Text::SubdomainStepDnsCloudflare)) (' ')
                        a href=(ADMIN_CLOUDFLARE) { (ui.t(Text::AdminCloudflareLink)) }
                    } @else if on {
                        (ui.t(Text::SubdomainStepDnsPublish)) (' ')
                        a href=(ADMIN_CLOUDFLARE) { (ui.t(Text::AdminCloudflareLink)) }
                    } @else {
                        (ui.t_with(Text::SubdomainStepDnsByHand, address))
                    }
                }
                @if send_to_caddy {
                    li {
                        (ui.t(Text::SubdomainStepSendCaddy)) (' ')
                        a href=(ADMIN_CADDY) { (ui.t(Text::AdminCaddyLink)) }
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_on_its_own_gets_the_domain() {
        assert_eq!(
            full_address("sonarr", Some("example.com")),
            "sonarr.example.com"
        );
        assert_eq!(
            full_address("\ttv.example.com\n", Some("example.com")),
            "tv.example.com"
        );
        assert_eq!(full_address("sonarr", None), "sonarr");
        assert_eq!(full_address("", Some("example.com")), "");
    }

    #[test]
    fn only_the_two_kinds_are_read() {
        assert_eq!(Kind::from_word("app"), Some(Kind::App));
        assert_eq!(Kind::from_word("website"), Some(Kind::Website));
        assert_eq!(Kind::from_word(&"app".to_uppercase()), None);
    }
}
