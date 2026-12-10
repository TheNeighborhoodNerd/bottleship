//! Users, Page access tab (2026-11-20): one table of everything someone
//! can open (pages, subdomains, dashboards) with its "who can open it"
//! setting, changeable in place.
//!
//! It keeps no copy of its own: each row reads and writes the same stored
//! setting the page, subdomain or dashboard has, through the same calls its
//! own settings page uses, so changing it here or there is the same change
//! (and the same activity log entry). The checks those pages make stay: an
//! app or a dashboard opened to everyone is asked about first, changing an
//! app needs two-factor, and a Co-Admin can't widen a dashboard showing the
//! Admin's machine.

use axum::http::StatusCode;
use axum::response::Response;
use maud::{Markup, html};

use crate::access::Access;
use crate::apps::{ApiKeyChange, AppForm, AppId};
use crate::auth::{AdminSession, GroupInfo, Session};
use crate::content::{PageForm, PageId};
use crate::dashboards::{DashboardForm, DashboardId, SaveRefused};
use crate::sites::SiteId;
use crate::web::form::FormAnswers;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_dashboards::{access_from, access_select, access_word, group_boxes};
use crate::web::pages::admin_sites::access_short;
use crate::web::pages::common::{
    ADMIN_APP, ADMIN_DASHBOARD, ADMIN_GROUPS, ADMIN_PAGE, ADMIN_PAGE_ACCESS, ADMIN_SITE,
    ADMIN_USERS, answer, redirect, server_error, with_status,
};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page, submit_button, tabs};
use crate::web::{Context, Posted, now};

/// The tabs at the top of Users: accounts, groups, and page access.
pub fn users_tabs(ui: &Ui, current: &str) -> Markup {
    tabs(
        ui,
        Text::UsersTabsLabel,
        &[
            (ADMIN_USERS, Text::UsersTabUsers),
            (ADMIN_GROUPS, Text::UsersTabGroups),
            (ADMIN_PAGE_ACCESS, Text::UsersTabPageAccess),
            // Invites make users, so they sit with them (#201).
            (
                crate::web::pages::common::ADMIN_INVITES,
                Text::UsersTabInvites,
            ),
        ],
        current,
    )
}

/// What a row is. The order here is the table's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Page,
    App,
    Website,
    Dashboard,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::App => "app",
            Self::Website => "website",
            Self::Dashboard => "dashboard",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        match word {
            "page" => Some(Self::Page),
            "app" => Some(Self::App),
            "website" => Some(Self::Website),
            "dashboard" => Some(Self::Dashboard),
            _ => None,
        }
    }

    fn name(self) -> Text {
        match self {
            Self::Page => Text::SidebarKindPage,
            Self::App => Text::SidebarKindApp,
            Self::Website => Text::SidebarKindSite,
            Self::Dashboard => Text::PageAccessKindDashboard,
        }
    }

    /// Where its own settings are.
    fn settings(self, id: i64) -> String {
        let path = match self {
            Self::Page => ADMIN_PAGE,
            Self::App => ADMIN_APP,
            Self::Website => ADMIN_SITE,
            Self::Dashboard => ADMIN_DASHBOARD,
        };
        format!("{path}?id={id}")
    }

    /// The choices: the same as on its own settings page.
    fn choices(self) -> &'static [(&'static str, Text)] {
        match self {
            Self::Dashboard => &crate::web::pages::admin_dashboards::DASHBOARD_ACCESS,
            _ => &CHOICES,
        }
    }
}

const CHOICES: [(&str, Text); 6] = [
    ("admins", Text::AccessAdminsChoice),
    ("super_users", Text::AccessSuperUsersChoice),
    ("power_users", Text::AccessPowerUsersChoice),
    ("signed_in", Text::AccessSignedInChoice),
    ("groups", Text::AccessGroupsChoice),
    ("everyone", Text::AccessEveryoneChoice),
];

/// One row: something someone can open.
struct Row {
    kind: Kind,
    id: i64,
    name: String,
    access: Access,
    /// A page still being written: admins only, whatever it says.
    draft: bool,
}

async fn rows(who: &AdminSession, context: &Context) -> Result<Vec<Row>, crate::auth::AuthError> {
    let state = &context.state;
    let mut rows = Vec::new();
    for page in state.pages().list(who).await? {
        rows.push(Row {
            kind: Kind::Page,
            id: page.id.get(),
            name: page.title,
            access: page.access,
            draft: page.draft,
        });
    }
    for app in state.apps().list().await? {
        rows.push(Row {
            kind: Kind::App,
            id: app.id.get(),
            name: app.address,
            access: app.access,
            draft: false,
        });
    }
    for site in state.sites().list(who).await? {
        rows.push(Row {
            kind: Kind::Website,
            id: site.id.get(),
            name: site.address,
            access: site.access,
            draft: false,
        });
    }
    for dashboard in state.dashboards().all(who).await? {
        rows.push(Row {
            kind: Kind::Dashboard,
            id: dashboard.id.get(),
            name: dashboard.name,
            access: dashboard.access,
            draft: false,
        });
    }
    // By kind, then name.
    rows.sort_by(|a, b| {
        (a.kind, a.name.to_lowercase(), a.id).cmp(&(b.kind, b.name.to_lowercase(), b.id))
    });
    Ok(rows)
}

/// `GET /admin/users/access`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("saved") => Some((NoticeKind::Done, Text::AccessSavedNotice)),
        Some("gone") => Some((NoticeKind::Important, Text::PageAccessGoneNotice)),
        Some("two_step") => Some((NoticeKind::Important, Text::AppsNeedTwoStep)),
        Some("status_add") => Some((NoticeKind::Important, Text::PageStatusNeedsTwoStep)),
        Some("status_widen") => Some((NoticeKind::Important, Text::PageStatusWideningNeedsTwoStep)),
        _ => None,
    };
    let (rows, groups) = match (
        rows(&who, &context).await,
        context.state.auth.groups(&who).await,
    ) {
        (Ok(rows), Ok(groups)) => (rows, groups),
        (Err(error), _) | (_, Err(error)) => return server_error(error),
    };
    let ui = Ui::current();
    let main = html! {
        h1 #access-heading { (ui.t(Text::PageAccessTitle)) }
        (users_tabs(&ui, ADMIN_PAGE_ACCESS))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        p { (ui.t(Text::PageAccessIntro)) }
        // One site's things at a time (#182): the others are a link away.
        @if ui.shell.several_sites() {
            nav.tabs aria-label=(ui.t(Text::SitePickerLabel)) {
                ul {
                    @for site in ui.shell.sites.iter() {
                        li {
                            a href=(crate::web::site_scope::with_site(ADMIN_PAGE_ACCESS, site.id))
                                aria-current=[(site.id == ui.shell.site).then_some("page")] {
                                (site.name)
                            }
                        }
                    }
                }
            }
        }
        @if rows.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::PageAccessNone, Text::PageAccessNoneHow, None))
        } @else {
            (table_box("access-heading", html! {
                table.page-access {
                    thead {
                        tr {
                            th scope="col" { (ui.t(Text::ColumnName)) }
                            th scope="col" { (ui.t(Text::PageAccessKindColumn)) }
                            th scope="col" { (ui.t(Text::ColumnWhoCanOpen)) }
                            th scope="col" { (ui.t(Text::PageAccessChangeColumn)) }
                        }
                    }
                    tbody {
                        @for row in &rows {
                            (row_markup(&ui, row, &groups))
                        }
                    }
                }
            }))
        }
    };
    page(&ui, Text::PageAccessTitle, false, main)
}

fn row_markup(ui: &Ui, row: &Row, groups: &[GroupInfo]) -> Markup {
    let key = format!("{}-{}", row.kind.word(), row.id);
    let ticked = match &row.access {
        Access::Groups(groups) => groups.clone(),
        _ => Vec::new(),
    };
    html! {
        tr #(key) {
            th scope="row" { a href=(row.kind.settings(row.id)) { (row.name) } }
            td { (ui.t(row.kind.name())) }
            td {
                (ui.t(access_short(&row.access)))
                @if row.draft { br; small { (ui.t(Text::DraftBadge)) } }
            }
            td {
                form.access-row method="post" action=(ADMIN_PAGE_ACCESS) {
                    (hidden_field("kind", row.kind.word()))
                    (hidden_field("id", &row.id.to_string()))
                    (access_select(ui, &format!("{key}-access"), None,
                        html! { (ui.t(Text::ColumnWhoCanOpen)) span.visually-hidden { (' ') (ui.t(Text::ForName)) (' ') (row.name) } },
                        row.kind.choices(), access_word(&row.access)))
                    (group_boxes(&key, None, html! { (ui.t(Text::AccessGroupsChoice)) }, groups, &ticked))
                    button.button.button-secondary type="submit" {
                        (ui.t(Text::SaveAccessButton))
                        span.visually-hidden { (' ') (ui.t(Text::ForName)) (' ') (row.name) }
                    }
                }
            }
        }
    }
}

fn back(notice: &str, kind: Kind, id: i64) -> Response {
    redirect(
        &[
            ADMIN_PAGE_ACCESS,
            "?notice=",
            notice,
            "#",
            kind.word(),
            "-",
            &id.to_string(),
        ]
        .concat(),
    )
}

/// `POST /admin/users/access`: changes one row's setting, by the same call
/// its own settings page makes.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(kind) = Kind::from_word(answer(&answers, "kind")) else {
        return redirect(ADMIN_PAGE_ACCESS);
    };
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_PAGE_ACCESS);
    };
    let access = access_from(answer(&answers, "access"), &answers);
    let state = &context.state;
    let (from, at) = (context.from, now());
    match kind {
        Kind::Page => {
            let page = match state.pages().get(&who, PageId::new(id)).await {
                Err(error) => return server_error(error),
                Ok(None) => return back("gone", kind, id),
                Ok(Some(page)) => page,
            };
            let form = PageForm {
                title: page.title,
                slug: page.slug,
                body: page.body,
                layout: page.layout,
                draft: page.draft,
                access,
                description: page.description,
            };
            let two_step = matches!(context.session, Some(Session::TwoStepAdmin(_)));
            match state
                .pages()
                .update(&who, PageId::new(id), form, two_step, from, at)
                .await
            {
                Err(error) => server_error(error),
                Ok(crate::content::SaveOutcome::Saved(_)) => back("saved", kind, id),
                Ok(crate::content::SaveOutcome::Refused(refused)) => {
                    if refused.contains(&crate::content::PageRefused::StatusNeedsTwoStep) {
                        back("status_add", kind, id)
                    } else {
                        back("status_widen", kind, id)
                    }
                }
                Ok(_) => back("gone", kind, id),
            }
        }
        Kind::Website => match state
            .sites()
            .set_access(&who, SiteId::new(id), access, from, at)
            .await
        {
            Err(error) => server_error(error),
            Ok(true) => back("saved", kind, id),
            Ok(false) => back("gone", kind, id),
        },
        Kind::App => {
            // What an app points at goes into the proxy's settings, so
            // changing an app needs two-factor, as on its own page.
            let Some(Session::TwoStepAdmin(two_step)) = &context.session else {
                return back("two_step", kind, id);
            };
            let app = match state.apps().get(AppId::new(id)).await {
                Err(error) => return server_error(error),
                Ok(None) => return back("gone", kind, id),
                Ok(Some(app)) => app,
            };
            if access == Access::Everyone && app.access != Access::Everyone && !confirmed(&answers)
            {
                return confirm_everyone(&answers, &app.address, Text::OpenAppBody);
            }
            let form = AppForm {
                name: app.name,
                address: app.address,
                upstream: app.upstream,
                access,
                home_only: app.home_only,
                api_key: ApiKeyChange::Keep,
                key_in_address: app.key_in_address,
                home_screen_icons: app.home_screen_icons,
            };
            match state
                .apps()
                .change(two_step, AppId::new(id), form, from, at)
                .await
            {
                Err(error) => server_error(error),
                Ok(true) => back("saved", kind, id),
                Ok(false) => back("gone", kind, id),
            }
        }
        Kind::Dashboard => {
            let dashboards = state.dashboards();
            let dashboard = match dashboards.get(&who, DashboardId::new(id)).await {
                Err(error) => return server_error(error),
                Ok(None) => return back("gone", kind, id),
                Ok(Some(dashboard)) => dashboard,
            };
            if access == Access::Everyone && !confirmed(&answers) {
                return confirm_everyone(&answers, &dashboard.name, Text::PublicDashboardBody);
            }
            let form = DashboardForm {
                name: dashboard.name,
                access,
                home_only: dashboard.home_only,
            };
            match dashboards
                .save(&who, DashboardId::new(id), form, from, at)
                .await
            {
                Err(error) => server_error(error),
                Ok(Ok(true)) => back("saved", kind, id),
                Ok(Ok(false)) => back("gone", kind, id),
                Ok(Err(SaveRefused::AdminsMachineTile(title))) => {
                    let ui = Ui::current();
                    let main = html! {
                        h1 { (ui.t(Text::DashboardMachineTileTitle)) }
                        p { (ui.t_with(Text::DashboardMachineTileBody, &title)) }
                        p { a href=(ADMIN_PAGE_ACCESS) { (ui.t(Text::PageAccessTitle)) } }
                    };
                    with_status(
                        StatusCode::CONFLICT,
                        page(&ui, Text::DashboardMachineTileTitle, true, main),
                    )
                }
                Ok(Err(SaveRefused::Name(_))) => back("gone", kind, id),
            }
        }
    }
}

fn confirmed(answers: &FormAnswers) -> bool {
    answer(answers, "open_ok") == "1"
}

/// The warning before an app or a dashboard is opened to everyone, as on its
/// own page. Sends the same form again, with `open_ok`, if the admin goes
/// ahead.
fn confirm_everyone(answers: &FormAnswers, name: &str, warning: Text) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::OpenToEveryoneTitle)) }
        p { strong { (name) } }
        (notice(&ui, NoticeKind::Important, warning))
        form method="post" action=(ADMIN_PAGE_ACCESS) {
            @for (field, value) in answers.pairs().filter(|(field, _)| *field != "open_ok") {
                input type="hidden" name=(field) value=(value);
            }
            (hidden_field("open_ok", "1"))
            (submit_button(&ui, Text::ConfirmPublicButton))
        }
        p { a href=(ADMIN_PAGE_ACCESS) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::OpenToEveryoneTitle, false, main)
}
