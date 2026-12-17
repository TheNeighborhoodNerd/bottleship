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
//!
//! The whole table is one form with one Save (2026-12-14). Each row also
//! says what it was when the page was made, and only rows that were changed
//! are saved, so nothing someone else changed meanwhile is put back.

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
use crate::web::pages::admin_dashboards::{access_from, access_word};
use crate::web::pages::common::{
    ADMIN_APP, ADMIN_DASHBOARD, ADMIN_GROUPS, ADMIN_PAGE, ADMIN_PAGE_ACCESS, ADMIN_SITE,
    ADMIN_USERS, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page, submit_button, tabs};
use crate::web::{Context, PostedList, now};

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
        Some("cut_off") => Some((NoticeKind::Important, Text::PageAccessCutOffNotice)),
        Some("admins_host") => Some((NoticeKind::Important, Text::PageAccessAdminsHostNotice)),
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
            form.table-form method="post" action=(ADMIN_PAGE_ACCESS) {
                (table_box("access-heading", html! {
                    table.slim.page-access {
                        thead {
                            tr {
                                th scope="col" { (ui.t(Text::ColumnName)) }
                                th scope="col" { (ui.t(Text::PageAccessKindColumn)) }
                                th scope="col" { (ui.t(Text::ColumnWhoCanOpen)) }
                            }
                        }
                        tbody {
                            @for row in &rows {
                                (row_markup(&ui, row, &groups))
                            }
                        }
                    }
                }))
                // Says the whole form arrived (see `changes`).
                (hidden_field("end", "1"))
                div.table-save { (submit_button(&ui, Text::PageAccessSaveButton)) }
            }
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
    let chosen = access_word(&row.access);
    html! {
        tr #(key) {
            th scope="row" {
                a href=(row.kind.settings(row.id)) { (row.name) }
                @if row.draft { (' ') small { (ui.t(Text::DraftBadge)) } }
            }
            td { (ui.t(row.kind.name())) }
            td {
                input type="hidden" name={ "was-" (key) } value=(signature(&row.access));
                select.text-input name={ "access-" (key) }
                    aria-label={ (ui.t(Text::ColumnWhoCanOpen)) (' ') (ui.t(Text::ForName)) (' ') (row.name) } {
                    @for (value, text) in row.kind.choices() {
                        option value=(value) selected[*value == chosen] { (ui.t(*text)) }
                    }
                }
                // Shown while "people in the groups" is chosen (CSS).
                @if !groups.is_empty() {
                    fieldset.row-boxes {
                        legend.visually-hidden { (ui.t(Text::AccessGroupsChoice)) (' ') (ui.t(Text::ForName)) (' ') (row.name) }
                        @for group in groups {
                            @let box_id = format!("{key}-group-{}", group.id.get());
                            div.choice {
                                input type="checkbox" id=(box_id) name={ "group-" (key) } value=(group.id.get())
                                    checked[ticked.contains(&group.id)];
                                label for=(box_id) { (group.name) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A rule as one word, with its groups: what a row was when it was shown.
fn signature(access: &Access) -> String {
    let mut words = vec![access_word(access).to_string()];
    if let Access::Groups(groups) = access {
        let mut ids: Vec<i64> = groups.iter().map(|group| group.get()).collect();
        ids.sort_unstable();
        words.extend(ids.into_iter().map(|id| id.to_string()));
    }
    words.join(",")
}

/// One thing whose rule was changed on the form.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    kind: Kind,
    id: i64,
    access: Access,
}

/// What the form changes: the rows that no longer say what they said. One
/// row can also be sent alone, as `kind`, `id`, `access` and its groups.
fn changes(answers: &FormAnswers) -> Vec<Change> {
    if let Some(kind) = answers.get("kind") {
        let id = answer(answers, "id").parse::<i64>().ok();
        return Kind::from_word(kind)
            .zip(id)
            .map(|(kind, id)| Change {
                kind,
                id,
                access: access_from(answer(answers, "access"), answers),
            })
            .into_iter()
            .collect();
    }
    let mut rows: Vec<(&str, &str)> = answers
        .pairs()
        .filter_map(|(name, was)| Some((name.strip_prefix("was-")?, was)))
        .collect();
    // A form longer than Bottleship reads is cut off: its last row may be
    // missing some of its groups, so it is left as it is.
    if answers.get("end").is_none() {
        rows.pop();
    }
    rows.into_iter()
        .filter_map(|(key, was)| {
            let (kind, id) = key.split_once('-')?;
            let (kind, id) = (Kind::from_word(kind)?, id.parse::<i64>().ok()?);
            let word = answers.get(&["access-", key].concat())?;
            let only = FormAnswers::from_pairs(
                answers
                    .all(&["group-", key].concat())
                    .map(|group| ("group".to_string(), group.to_string()))
                    .collect(),
            );
            let access = access_from(word, &only);
            (signature(&access) != was).then_some(Change { kind, id, access })
        })
        .collect()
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

/// `POST /admin/users/access`: saves every row that was changed.
pub async fn save(who: AdminSession, PostedList { context, answers }: PostedList) -> Response {
    // The whole table, but not its last field: some rows are missing.
    if answers.get("kind").is_none() && answers.get("end").is_none() {
        return redirect(&[ADMIN_PAGE_ACCESS, "?notice=cut_off"].concat());
    }
    let changes = changes(&answers);
    if changes.is_empty() {
        return redirect(ADMIN_PAGE_ACCESS);
    }
    if !confirmed(&answers) {
        let mut opened = Vec::new();
        for change in &changes {
            match opens_to_everyone(&who, &context, change).await {
                Err(error) => return server_error(error),
                Ok(Some(asked)) => opened.push(asked),
                Ok(None) => {}
            }
        }
        if !opened.is_empty() {
            return confirm_everyone(&answers, &opened);
        }
    }
    // Every row is tried; the first that couldn't be saved is the one said.
    let mut refused = None;
    let one = match changes.as_slice() {
        [one] => Some((one.kind, one.id)),
        _ => None,
    };
    for Change { kind, id, access } in changes {
        match apply(&who, &context, kind, id, access).await {
            Err(answer) => return *answer,
            Ok("saved") => {}
            Ok(notice) => {
                refused.get_or_insert((notice, kind, id));
            }
        }
    }
    match (refused, one) {
        (Some((notice, kind, id)), _) => back(notice, kind, id),
        (None, Some((kind, id))) => back("saved", kind, id),
        (None, None) => redirect(&[ADMIN_PAGE_ACCESS, "?notice=saved"].concat()),
    }
}

/// An app or a dashboard this change opens to everyone: its name and the
/// warning, as on its own page.
async fn opens_to_everyone(
    who: &AdminSession,
    context: &Context,
    change: &Change,
) -> Result<Option<(String, Text)>, crate::auth::AuthError> {
    if change.access != Access::Everyone {
        return Ok(None);
    }
    let state = &context.state;
    Ok(match change.kind {
        // Without two-factor the app isn't changed, so there is nothing to ask.
        Kind::App if matches!(context.session, Some(Session::TwoStepAdmin(_))) => state
            .apps()
            .get(AppId::new(change.id))
            .await?
            .filter(|app| app.access != Access::Everyone)
            .map(|app| (app.address, Text::OpenAppBody)),
        Kind::Dashboard => state
            .dashboards()
            .get(who, DashboardId::new(change.id))
            .await?
            .map(|dashboard| (dashboard.name, Text::PublicDashboardBody)),
        _ => None,
    })
}

/// Changes one setting, by the same call its own settings page makes. `Ok`
/// is the notice to show.
async fn apply(
    who: &AdminSession,
    context: &Context,
    kind: Kind,
    id: i64,
    access: Access,
) -> Result<&'static str, Box<Response>> {
    let failed = |error| Box::new(server_error(error));
    let state = &context.state;
    let (from, at) = (context.from, now());
    match kind {
        Kind::Page => {
            let page = match state.pages().get(who, PageId::new(id)).await {
                Err(error) => return Err(failed(error)),
                Ok(None) => return Ok("gone"),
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
                .update(who, PageId::new(id), form, two_step, from, at)
                .await
            {
                Err(error) => Err(failed(error)),
                Ok(crate::content::SaveOutcome::Saved(_)) => Ok("saved"),
                Ok(crate::content::SaveOutcome::Refused(refused)) => {
                    if refused.contains(&crate::content::PageRefused::StatusNeedsTwoStep) {
                        Ok("status_add")
                    } else {
                        Ok("status_widen")
                    }
                }
                Ok(_) => Ok("gone"),
            }
        }
        Kind::Website => match state
            .sites()
            .set_access(who, SiteId::new(id), access, from, at)
            .await
        {
            Err(error) => Err(failed(error)),
            Ok(true) => Ok("saved"),
            Ok(false) => Ok("gone"),
        },
        Kind::App => {
            // What an app points at goes into the proxy's settings, so
            // changing an app needs two-factor, as on its own page.
            let Some(Session::TwoStepAdmin(two_step)) = &context.session else {
                return Ok("two_step");
            };
            let app = match state.apps().get(AppId::new(id)).await {
                Err(error) => return Err(failed(error)),
                Ok(None) => return Ok("gone"),
                Ok(Some(app)) => app,
            };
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
                Err(error) => Err(failed(error)),
                Ok(true) => Ok("saved"),
                Ok(false) => Ok("gone"),
            }
        }
        Kind::Dashboard => {
            let dashboards = state.dashboards();
            let dashboard = match dashboards.get(who, DashboardId::new(id)).await {
                Err(error) => return Err(failed(error)),
                Ok(None) => return Ok("gone"),
                Ok(Some(dashboard)) => dashboard,
            };
            let form = DashboardForm {
                name: dashboard.name,
                access,
                home_only: dashboard.home_only,
            };
            match dashboards
                .save(who, DashboardId::new(id), form, from, at)
                .await
            {
                Err(error) => Err(failed(error)),
                Ok(Ok(true)) => Ok("saved"),
                Ok(Ok(false)) => Ok("gone"),
                Ok(Err(SaveRefused::AdminsMachineTile(_))) => Ok("admins_host"),
                Ok(Err(SaveRefused::Name(_))) => Ok("gone"),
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
fn confirm_everyone(answers: &FormAnswers, opened: &[(String, Text)]) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::OpenToEveryoneTitle)) }
        @for (name, warning) in opened {
            p { strong { (name) } }
            (notice(&ui, NoticeKind::Important, *warning))
        }
        form method="post" action=(ADMIN_PAGE_ACCESS) {
            (hidden_field("open_ok", "1"))
            @for (field, value) in answers.pairs().filter(|(field, _)| *field != "open_ok") {
                input type="hidden" name=(field) value=(value);
            }
            (submit_button(&ui, Text::ConfirmPublicButton))
        }
        p { a href=(ADMIN_PAGE_ACCESS) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::OpenToEveryoneTitle, false, main)
}
