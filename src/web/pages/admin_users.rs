//! Users in the admin backend (roadmap step 6, f09 and f42): the list of
//! accounts in one table (rank and groups changed in place), adding one,
//! and deleting one.

use crate::web::confirm::{Confirmed, HighRisk};
use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{
    ACCESS_DAYS_MAX, AccessAction, AccountChange, AccountId, AccountListing, AdminSession,
    EmailChange, EmailForRefused, GroupId, GroupInfo, LockReason, MIN_PASSWORD_CHARS,
    NewAccountOutcome, PasswordResetOutcome, Rank, Role, SecondStep, Service,
};
use crate::web::clock::Moment;
use crate::web::form::FormAnswers;
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_INVITES, ADMIN_JELLYFIN_IMPORT, ADMIN_PLEX_IMPORT, ADMIN_USER_ACCESS, ADMIN_USER_DELETE,
    ADMIN_USER_EMAIL, ADMIN_USER_NEW, ADMIN_USER_PASSWORD, ADMIN_USERS, answer, button_with_value,
    problem_for, redirect, server_error,
};
use crate::web::pages::email_links::{LinkSent, send_confirm};
use crate::web::pages::setup::{form_problems, new_account_problem};
use crate::web::text::Text;
use crate::web::ui::hidden_field;
use crate::web::ui::{
    Checkbox, Choice, InputKind, NoticeKind, Problem, TextField, Ui, checkboxes, choices, notice,
    page, problem_list, row_box_name, screen_reader_context, secondary_button, submit_button,
    text_field,
};
use crate::web::user_table::{self, Key, PAGE_SIZES, View};
use crate::web::{Context, Posted, now};

/// The ranks someone can be given in the table, highest first (never
/// "Admin": there is one, who installed Bottleship).
const RANK_LADDER: [Rank; 4] = [Rank::CoAdmin, Rank::SuperUser, Rank::PowerUser, Rank::User];

/// The same ranks, with longer words, for "Add a user".
const RANKS: [Choice; 4] = [
    Choice {
        value: "co_admin",
        label: Text::RankCoAdminChoice,
    },
    Choice {
        value: "super_user",
        label: Text::RankSuperUserChoice,
    },
    Choice {
        value: "power_user",
        label: Text::RankPowerUserChoice,
    },
    Choice {
        value: "user",
        label: Text::RankUserChoice,
    },
];

/// A rank's name on screen.
pub fn rank_text(rank: Rank) -> Text {
    match rank {
        Rank::Admin => Text::RankAdmin,
        Rank::CoAdmin => Text::RankCoAdmin,
        Rank::SuperUser => Text::RankSuperUser,
        Rank::PowerUser => Text::RankPowerUser,
        Rank::User => Text::RankUser,
    }
}

/// The rank a form asked for. Anything that isn't one of the choices is a
/// plain User: a garbled form can't make anyone more powerful.
fn rank_from(answers: &FormAnswers) -> Rank {
    Rank::from_key(answer(answers, "rank"))
        .filter(|rank| *rank != Rank::Admin)
        .unwrap_or(Rank::User)
}

/// `GET /admin/users`: one table of everyone, where each row is edited in
/// place (rank and groups) and saved with that row's button, like
/// Organizr's user management.
pub async fn list(who: AdminSession, context: Context) -> Response {
    render_list(&who, &context).await
}

/// The Users tab: everyone with an account, and their rank.
async fn render_list(who: &AdminSession, context: &Context) -> Response {
    let problems: &[Problem] = &[];
    let ui = Ui::current();
    let auth = &context.state.auth;
    let alerts = match auth.alerts(who, now()).await {
        Err(error) => return server_error(error),
        Ok(alerts) => alerts,
    };
    let (accounts, groups) = match (auth.accounts(who).await, auth.groups(who).await) {
        (Err(error), _) | (_, Err(error)) => return server_error(error),
        (Ok(accounts), Ok(groups)) => (accounts, groups),
    };
    // Locking ends Bottleship's access only: say where a locked person still
    // has an account of their own (#315).
    let mut in_apps: std::collections::HashMap<i64, Vec<String>> = std::collections::HashMap::new();
    for account in accounts.iter().filter(|account| account.locked.is_some()) {
        let id = account.id.get();
        if let Ok(made) = context
            .state
            .db
            .read(move |db| crate::onboarding::accounts_of(db, id))
            .await
        {
            in_apps.insert(id, made.into_iter().map(|made| made.app_name).collect());
        }
    }
    let message = match context.query.get("notice") {
        Some("created") => Some((NoticeKind::Done, Text::UserCreatedNotice)),
        Some("saved") => Some((NoticeKind::Done, Text::UserSavedNotice)),
        Some("gone") => Some((NoticeKind::Important, Text::UserGoneNotice)),
        Some("deleted") => Some((NoticeKind::Done, Text::UserDeletedNotice)),
        Some("owner") => Some((NoticeKind::Important, Text::CantChangeOwnerNotice)),
        Some("email_sent") => Some((NoticeKind::Done, Text::EmailSetSentNotice)),
        Some("email_no_mail") => Some((NoticeKind::Important, Text::EmailSavedNoMailNotice)),
        Some("email_failed") => Some((NoticeKind::Important, Text::EmailSavedFailedNotice)),
        Some("email_removed") => Some((NoticeKind::Done, Text::EmailRemovedNotice)),
        Some("email_unchanged") => Some((NoticeKind::Done, Text::EmailUnchangedNotice)),
        Some("from_jellyfin") => Some((NoticeKind::Important, Text::PasswordIsJellyfinsNotice)),
        Some("from_plex") => Some((NoticeKind::Important, Text::PasswordIsPlexsNotice)),
        Some("from_provider") => Some((NoticeKind::Important, Text::PasswordIsProvidersNotice)),
        Some("yourself") => Some((NoticeKind::Important, Text::CantChangeYourselfNotice)),
        Some("outranked") => Some((NoticeKind::Important, Text::CantResetHigherRankNotice)),
        Some("co_admin_by_admin") => Some((NoticeKind::Important, Text::CoAdminByAdminOnly)),
        Some("access_saved") => Some((NoticeKind::Done, Text::AccessChangedNotice)),
        Some("access_locked_now") => Some((NoticeKind::Done, Text::AccessLockedNotice)),
        Some("access_unlocked") => Some((NoticeKind::Done, Text::AccessUnlockedNotice)),
        Some("access_admin") => Some((NoticeKind::Important, Text::AccessIsAdminNotice)),
        Some("access_locked") => Some((NoticeKind::Important, Text::AccessIsLockedNotice)),
        Some("access_days") => Some((
            NoticeKind::Important,
            Text::AccessBadDaysNotice {
                max: i64::from(crate::auth::ACCESS_DAYS_MAX),
            },
        )),
        Some("access_cant_unlock") => Some((NoticeKind::Important, Text::AccessCantUnlockNotice)),
        _ => None,
    };

    let imports = import_buttons(&ui, who, context).await;
    // Search, sort and pages (from Organizr's Manage Users).
    let view = View::parse(
        context.query.get("q"),
        context.query.get("sort"),
        context.query.get("dir"),
        context.query.get("page"),
        context.query.get("per"),
    );
    let registered: std::collections::HashMap<i64, i64> = context
        .state
        .db
        .read(user_table::registered_at)
        .await
        .unwrap_or_default();
    let slice = user_table::apply(&accounts, &registered, &view);
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::UsersTitle), crate::web::ui::PageHead::lead(ui.t(Text::UsersIntro)).more(ui.t(Text::UsersIntroMore)).id("users-heading")))
        (super::admin_page_access::users_tabs(&ui, ADMIN_USERS))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        (crate::web::pages::admin::alerts_section(&ui, &alerts))
        div.users-bar {
            a.button href=(ADMIN_INVITES) { (ui.t(Text::InviteSomeoneLink)) }
            a.button.button-secondary href=(ADMIN_USER_NEW) { (ui.t(Text::AddUserLink)) }
            (imports)
        }
        (access_lists(&ui, &accounts, &in_apps))
        (search_bar(&ui, &view))
        @if slice.rows.is_empty() {
            p { (ui.t(Text::UsersNoMatch)) }
        } @else {
        (table_box("users-heading", html! {
            table.users.stack {
                thead {
                    tr {
                        (sort_heading(&ui, &view, Key::Name, Text::ColumnUsername))
                        (sort_heading(&ui, &view, Key::Role, Text::ColumnRole))
                        @if !groups.is_empty() {
                            th scope="col" { (ui.t(Text::ColumnGroups)) }
                        }
                        th scope="col" { (ui.t(Text::ColumnTwoFactor)) }
                        (sort_heading(&ui, &view, Key::Locked, Text::ColumnTimeLimit))
                        (sort_heading(&ui, &view, Key::Registered, Text::ColumnRegistered))
                        th scope="col" { span.visually-hidden { (ui.t(Text::ColumnActions)) } }
                    }
                }
                tbody {
                    @for account in &slice.rows {
                        (user_row(&ui, who, account, &groups, registered.get(&account.id.get()).copied()))
                    }
                }
            }
        }))
        (pager(&ui, &view, &slice))
        }
        // A warning: it is about trusting someone with the server (#234).
        p { strong { (ui.t(Text::NoticeImportant)) } (' ') (ui.t(Text::CoAdminWarning)) }
    };
    page(&ui, Text::UsersTitle, !problems.is_empty(), main)
}

/// The import buttons of Sign-in options, here too. Each shows only for the
/// owner, and only once that service is connected and can be read; both
/// post to the same place as there. With neither, a link to Sign-in
/// options, where they are connected (and which says what is wrong).
pub(super) async fn import_buttons(ui: &Ui, who: &AdminSession, context: &Context) -> Markup {
    let owner = crate::web::pages::common::is_owner(context, who.account_id()).await;
    let jellyfin = owner
        && matches!(
            context.state.jellyfin.connection().await,
            Ok(Some((_, Some(_))))
        );
    let plex = owner
        && context
            .state
            .plex
            .status()
            .await
            .is_ok_and(|status| status.has_token && status.server.is_some());
    html! {
        @if jellyfin {
            form method="post" action=(ADMIN_JELLYFIN_IMPORT) data-busy=(ui.t(Text::ImportPeopleAskingJellyfin)) {
                (secondary_button(ui, Text::JellyfinImportButton, None))
            }
        }
        @if plex {
            form method="post" action=(ADMIN_PLEX_IMPORT) data-busy=(ui.t(Text::ImportPeopleAskingPlex)) {
                (secondary_button(ui, Text::PlexImportButton, None))
            }
        }
        @if !jellyfin && !plex {
            a.button.button-secondary href=(crate::web::pages::common::ADMIN_LOGINS) { (ui.t(Text::UsersImportLink)) }
        }
    }
}

/// The button that opens a row's menu: three dots.
pub(super) const MENU_DOTS: &str = "⋯";

/// One person's row. A `form` can't wrap a table row, so the row's form
/// sits in the last cell and the boxes elsewhere in the row join it with
/// `form="user-7"` (plain HTML, no scripts).
/// A column heading that sorts by it: first up, then down, then as before.
fn sort_heading(ui: &Ui, view: &View, key: Key, text: Text) -> Markup {
    let state = match view.sort {
        Some((now, true)) if now == key => Some("ascending"),
        Some((now, false)) if now == key => Some("descending"),
        _ => None,
    };
    html! {
        th scope="col" aria-sort=[state] {
            a.sort-link href=(view.link(ADMIN_USERS, view.next_sort(key), 1, view.size)) {
                (ui.t(text))
            }
        }
    }
}

/// Search by name or email address, and how many to show on a page. A plain
/// form that goes by address, so it works without a script.
fn search_bar(ui: &Ui, view: &View) -> Markup {
    let cleared = View {
        search: String::new(),
        ..view.clone()
    };
    html! {
        form.users-search method="get" action=(ADMIN_USERS) role="search" {
            @if let Some((key, up)) = view.sort {
                (hidden_field("sort", key.word()))
                (hidden_field("dir", if up { "up" } else { "down" }))
            }
            label for="users-q" { (ui.t(Text::UsersSearchLabel)) }
            (' ')
            input.text-input id="users-q" type="search" name="q" value=(view.search) maxlength="60" autocomplete="off";
            (' ')
            label for="users-per" { (ui.t(Text::UsersPerPageLabel)) }
            (' ')
            select.text-input id="users-per" name="per" {
                @for size in PAGE_SIZES {
                    option value=(size) selected[size == view.size] { (size) }
                }
            }
            (' ')
            (secondary_button(ui, Text::UsersSearchButton, None))
            @if !view.search.is_empty() {
                (' ')
                a href=(cleared.link(ADMIN_USERS, cleared.sort, 1, cleared.size)) { (ui.t(Text::UsersClearSearch)) }
            }
        }
    }
}

/// How many are shown, and Previous / Next when there is more than a page.
fn pager(ui: &Ui, view: &View, slice: &user_table::Slice<'_>) -> Markup {
    html! {
        p.users-count { (ui.t(Text::UsersCount { shown: slice.rows.len(), total: slice.total })) }
        @if slice.pages > 1 {
            nav.users-pages aria-label=(ui.t(Text::UsersPagesLabel)) {
                @if slice.page > 1 {
                    a rel="prev" href=(view.link(ADMIN_USERS, view.sort, slice.page - 1, view.size)) { (ui.t(Text::UsersPagePrevious)) }
                    (' ')
                }
                span { (ui.t(Text::UsersPageOf { page: slice.page, pages: slice.pages })) }
                @if slice.page < slice.pages {
                    (' ')
                    a rel="next" href=(view.link(ADMIN_USERS, view.sort, slice.page + 1, view.size)) { (ui.t(Text::UsersPageNext)) }
                }
            }
        }
    }
}

fn user_row(
    ui: &Ui,
    who: &AdminSession,
    account: &AccountListing,
    groups: &[GroupInfo],
    registered: Option<i64>,
) -> maud::Markup {
    let id = account.id.get().to_string();
    let form_id = format!("user-{id}");
    let rank_id = format!("rank-{id}");
    // THE admin, and you yourself, keep their rank and can't be deleted
    // here, so the row shows the rank as words and offers no Delete.
    let fixed = account.owner || account.id == who.account_id();
    let two_factor = match account.second_step {
        SecondStep::SetUp => Text::TwoFactorOnShort,
        SecondStep::NotSetUp => Text::TwoFactorOffShort,
    };
    let ticked: Vec<GroupId> = account.groups.iter().map(|group| group.id).collect();
    html! {
        tr {
            th scope="row" {
                (account.username)
                @if account.owner {
                    br; small { (ui.t(Text::OwnerBadge)) }
                }
                @if account.must_change_password {
                    br; small { (ui.t(Text::MustChangeBadge)) }
                }
                @if let Some(email) = &account.email {
                    br; small { (email.address) }
                    @if !email.confirmed {
                        br; small { (ui.t(Text::EmailWaitingShort)) }
                    }
                }
            }
            td data-label=(ui.t(Text::ColumnRole)) {
                @if fixed {
                    (ui.t(rank_text(account.rank)))
                } @else {
                    label.visually-hidden for=(rank_id) {
                        (row_box_name(ui, Text::ColumnRole, &account.username))
                    }
                    select.text-input id=(rank_id) name="rank" form=(form_id) {
                        @for rank in RANK_LADDER {
                            option value=(rank.key()) selected[rank == account.rank] {
                                (ui.t(rank_text(rank)))
                            }
                        }
                    }
                }
            }
            @if !groups.is_empty() {
                td data-label=(ui.t(Text::ColumnGroups)) {
                    fieldset.row-boxes {
                        legend.visually-hidden {
                            (row_box_name(ui, Text::ColumnGroups, &account.username))
                        }
                        @for group in groups {
                            @let box_id = format!("group-{id}-{}", group.id.get());
                            div.choice {
                                input type="checkbox" id=(box_id) name="group"
                                    value=(group.id.get()) form=(form_id)
                                    checked[ticked.contains(&group.id)];
                                label for=(box_id) { (group.name) }
                            }
                        }
                    }
                }
            }
            td.users-fact.users-quiet[account.second_step == SecondStep::NotSetUp] data-label=(ui.t(Text::ColumnTwoFactor)) { (ui.t(two_factor)) }
            td.users-fact.users-quiet[account.role != Role::Member || (account.locked.is_none() && account.access_until.is_none())]
                data-label=(ui.t(Text::ColumnTimeLimit)) { (access_row_words(ui, account)) }
            td.users-fact data-label=(ui.t(Text::ColumnRegistered)) {
                @if let Some(at) = registered {
                    (Moment::in_zone(at, &jiff::tz::TimeZone::UTC).shown)
                }
            }
            td.users-actions {
                // Only a row with something to change has a Save, and it is
                // a quiet one: a page of rows isn't a page of main buttons
                // (#201, #234). The Admin's own row has nothing to save.
                @if !fixed || !groups.is_empty() {
                    form.row-form id=(form_id) method="post" action=(ADMIN_USERS) {
                        (crate::web::ui::hidden_field("id", &id))
                        button.button.button-secondary type="submit" {
                            (ui.t(Text::SaveRowButton))
                            (screen_reader_context(ui, Text::ForName, &account.username))
                        }
                    }
                }
                // Everything else about them, in a menu (#504): a `details`, so
                // it needs no script. Your own row has none.
                @if account.id != who.account_id() {
                    details.users-menu name="users-menu" {
                        summary title=(ui.t(Text::UsersMenuLabel)) {
                            span aria-hidden="true" { (MENU_DOTS) }
                            span.visually-hidden { (row_box_name(ui, Text::UsersMenuLabel, &account.username)) }
                        }
                        ul {
                            // Nobody affects a higher rank (2026-11-15): above any
                            // admin there is only the Admin, whose password is reset on
                            // the server.
                            @if !account.owner && account.external.is_none() {
                                li {
                                    a href=(format!("{}?id={}", ADMIN_USER_PASSWORD, id)) {
                                        (ui.t(Text::NewPasswordLink))
                                        (screen_reader_context(ui, Text::UserActionContext, &account.username))
                                    }
                                }
                            }
                            li {
                                a href=(format!("{}?id={}", crate::web::pages::common::ADMIN_USER_PLACES, id)) {
                                    (ui.t(Text::AdminUserPlacesHeading))
                                    (screen_reader_context(ui, Text::UserActionContext, &account.username))
                                }
                            }
                            li {
                                a href=(format!("{}?id={}", ADMIN_USER_EMAIL, id)) {
                                    (ui.t(Text::SetEmailLink))
                                    (screen_reader_context(ui, Text::UserActionContext, &account.username))
                                }
                            }
                            // Only members' access can end, and nobody changes their own.
                            @if account.role == Role::Member {
                                li {
                                    a href=(format!("{}?id={}", ADMIN_USER_ACCESS, id)) {
                                        (ui.t(Text::AccessChangeLink))
                                        (screen_reader_context(ui, Text::UserActionContext, &account.username))
                                    }
                                }
                            }
                            @if !fixed {
                                li {
                                    a.users-delete href=(format!("{}?id={}", ADMIN_USER_DELETE, id)) {
                                        (ui.t(Text::DeleteUserLink))
                                        (screen_reader_context(ui, Text::UserActionContext, &account.username))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `POST /admin/users`: one row of the table. The rank is left alone when
/// the row had no rank box (THE admin, yourself) or the form asks for
/// anything but the four ranks on offer (a tampered "admin", say).
pub async fn save_row(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    // Making someone a Co-Admin is high risk (#514); saving the row of
    // someone who already is one isn't.
    let becomes_co_admin = Rank::from_key(answer(&posted.answers, "rank")) == Some(Rank::CoAdmin)
        && match account_id_from(answer(&posted.answers, "id")) {
            None => false,
            Some(id) => !matches!(
                posted.context.state.auth.account(&who, id).await,
                Ok(Some(account)) if account.rank == Rank::CoAdmin
            ),
        };
    let posted = if becomes_co_admin {
        match crate::web::confirm::high_risk(posted, ADMIN_USERS).await {
            Err(ask) => return ask,
            Ok(posted) => posted,
        }
    } else {
        posted
    };
    let Posted { context, answers } = posted;
    let auth = &context.state.auth;
    let Some(id) = account_id_from(answer(&answers, "id")) else {
        return redirect("/admin/users?notice=gone");
    };
    if let Some(rank) = Rank::from_key(answer(&answers, "rank")).filter(|rank| *rank != Rank::Admin)
    {
        // Only THE Admin makes a Co-Admin (#178); said in words, not as
        // "outranked". `set_rank` refuses it too.
        if rank == Rank::CoAdmin
            && !crate::web::pages::common::is_owner(&context, who.account_id()).await
        {
            let already = match auth.account(&who, id).await {
                Ok(Some(account)) => account.rank == Rank::CoAdmin,
                _ => false,
            };
            if !already {
                return redirect("/admin/users?notice=co_admin_by_admin");
            }
        }
        match auth.set_rank(&who, id, rank, context.from, now()).await {
            Err(error) => return server_error(error),
            Ok(AccountChange::Done) => {}
            Ok(refused) => return change_answer(refused, "saved"),
        }
    }
    match auth
        .set_account_groups(&who, id, ticked_groups(&answers), context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(change) => change_answer(change, "saved"),
    }
}

/// The groups ticked on a form, as numbers. Anything that isn't a number is
/// skipped; numbers that aren't real groups are ignored by the back end.
pub fn ticked_groups(answers: &FormAnswers) -> Vec<GroupId> {
    answers
        .all("group")
        .filter_map(|value| value.parse::<i64>().ok())
        .map(GroupId::new)
        .collect()
}

pub fn group_boxes(groups: &[GroupInfo], ticked: &[GroupId]) -> Vec<Checkbox> {
    groups
        .iter()
        .map(|group| Checkbox {
            value: group.id.get().to_string(),
            label: group.name.clone(),
            checked: ticked.contains(&group.id),
        })
        .collect()
}

// ----- adding a user --------------------------------------------------------

/// `GET /admin/users/new`.
pub async fn new_form(who: AdminSession, context: Context) -> Response {
    let groups = match context.state.auth.groups(&who).await {
        Err(error) => return server_error(error),
        Ok(groups) => groups,
    };
    let spaces = crate::auth::SpacesAllowed::for_new_names(&context.state.jellyfin).await;
    new_user_page(
        &Ui::current(),
        &groups,
        &FormAnswers::default(),
        &[],
        spaces,
    )
}

/// `POST /admin/users/new`.
pub async fn create(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    let posted = if rank_from(&posted.answers) == Rank::CoAdmin {
        match crate::web::confirm::high_risk(posted, crate::web::pages::common::ADMIN_USER_NEW)
            .await
        {
            Err(ask) => return ask,
            Ok(posted) => posted,
        }
    } else {
        posted
    };
    let Posted { context, answers } = posted;
    let auth = &context.state.auth;
    let groups = match auth.groups(&who).await {
        Err(error) => return server_error(error),
        Ok(groups) => groups,
    };
    let ui = Ui::current();

    let password = answer(&answers, "password");
    let spaces = crate::auth::SpacesAllowed::for_new_names(&context.state.jellyfin).await;
    let problems = form_problems(
        answer(&answers, "username"),
        password,
        answer(&answers, "password_again"),
        spaces,
    );
    if !problems.is_empty() {
        return new_user_page(&ui, &groups, &answers, &problems, spaces);
    }
    let rank = rank_from(&answers);
    let outcome = auth
        .create_account_in_groups(
            &who,
            answer(&answers, "username"),
            password,
            rank,
            ticked_groups(&answers),
            Some(context.from),
            spaces,
            now(),
        )
        .await;
    match outcome {
        Err(error) => server_error(error),
        Ok(NewAccountOutcome::Created(_)) => redirect("/admin/users?notice=created"),
        Ok(refused) => match new_account_problem(refused) {
            Some(problem) => new_user_page(&ui, &groups, &answers, &[problem], spaces),
            None => redirect(ADMIN_USERS),
        },
    }
}

fn new_user_page(
    ui: &Ui,
    groups: &[GroupInfo],
    answers: &FormAnswers,
    problems: &[Problem],
    spaces: crate::auth::SpacesAllowed,
) -> Response {
    let ticked = ticked_groups(answers);
    let rank = rank_from(answers).key();
    let main = html! {
        (problem_list(ui, problems))
        h1 { (ui.t(Text::NewUserTitle)) }
        p { (ui.t(Text::NewUserIntro)) }
        form method="post" action=(ADMIN_USER_NEW) novalidate {
            (text_field(ui, &TextField {
                name: "username",
                label: Text::UsernameLabel,
                hint: Some(super::join::username_hint(spaces)),
                value: answer(answers, "username"),
                problem: problem_for(problems, "username"),
                autocomplete: "off",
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
            (choices(ui, "rank", Text::RankLegend, &RANKS, rank))
            p.hint { (ui.t(Text::CoAdminWarning)) }
            (checkboxes(ui, "group", Text::GroupsLegend, &group_boxes(groups, &ticked), Text::NoGroupsToChoose))
            (submit_button(ui, Text::CreateUserButton))
        }
    };
    page(ui, Text::NewUserTitle, !problems.is_empty(), main)
}

fn account_id_from(text: &str) -> Option<AccountId> {
    text.parse::<i64>().ok().map(AccountId::new)
}

// ----- ranks and deleting -----------------------------------------------------

fn change_answer(change: AccountChange, done: &str) -> Response {
    match change {
        AccountChange::Done => redirect(&format!("{}?notice={done}", ADMIN_USERS)),
        AccountChange::Gone => redirect("/admin/users?notice=gone"),
        AccountChange::IsOwner => redirect("/admin/users?notice=owner"),
        AccountChange::IsYou => redirect("/admin/users?notice=yourself"),
        AccountChange::Outranked => redirect("/admin/users?notice=outranked"),
        AccountChange::IsAdmin => redirect("/admin/users?notice=access_admin"),
        AccountChange::IsLocked => redirect("/admin/users?notice=access_locked"),
        AccountChange::BadDays => redirect("/admin/users?notice=access_days"),
        AccountChange::CantUnlock => redirect("/admin/users?notice=access_cant_unlock"),
    }
}

/// `GET /admin/users/delete?id=7`: asks first.
pub async fn confirm_delete(who: AdminSession, context: Context) -> Response {
    let Some(id) = context.query.get("id").and_then(account_id_from) else {
        return redirect("/admin/users?notice=gone");
    };
    let account = match context.state.auth.account(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect("/admin/users?notice=gone"),
        Ok(Some(account)) => account,
    };
    // Say at once what the delete itself would answer (same order as
    // `delete_account`), instead of asking "are you sure?" first.
    if account.owner {
        return change_answer(AccountChange::IsOwner, "deleted");
    }
    if account.id == who.account_id() {
        return change_answer(AccountChange::IsYou, "deleted");
    }
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::DeleteUserTitle)) }
        dl {
            dt { (ui.t(Text::ColumnUsername)) }
            dd { (account.username) }
        }
        p { (ui.t(Text::DeleteUserBody)) }
        (button_with_value(&ui, ADMIN_USER_DELETE, "id", &account.id.get().to_string(), Text::ConfirmDeleteUserButton, None))
        p { a href=(ADMIN_USERS) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::DeleteUserTitle, false, main)
}

/// `POST /admin/users/delete`.
pub async fn delete(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = account_id_from(answer(&answers, "id")) else {
        return redirect("/admin/users?notice=gone");
    };
    // The app accounts Bottleship made for them (step 37), listed before
    // the account goes, removed once it has.
    let member = id.get();
    let made = context
        .state
        .db
        .read(move |db| crate::onboarding::accounts_of(db, member))
        .await
        .unwrap_or_default();
    match context
        .state
        .auth
        .delete_account(&who, id, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(crate::auth::AccountChange::Done) => {
            let sealer = context.state.auth.widget_sealer();
            let (mut failed, mut by_hand) = (false, false);
            for account in &made {
                match crate::onboarding::remove_account(
                    &context.state.db,
                    &sealer,
                    account,
                    Some(who.account_id().get()),
                    context.from,
                )
                .await
                {
                    Ok(crate::onboarding::Removal::Removed) => {}
                    Ok(crate::onboarding::Removal::ByHand) => by_hand = true,
                    Ok(crate::onboarding::Removal::Failed) | Err(_) => failed = true,
                }
            }
            if failed {
                redirect(&[super::common::ADMIN_APP_ACCESS, "?notice=remove_failed"].concat())
            } else if by_hand {
                redirect(&[super::common::ADMIN_APP_ACCESS, "?notice=lock_by_hand"].concat())
            } else {
                change_answer(crate::auth::AccountChange::Done, "deleted")
            }
        }
        Ok(change) => change_answer(change, "deleted"),
    }
}

// ----- a new password -----------------------------------------------------

/// `GET /admin/users/password?id=7`: asks first. Any admin may do this for
/// anyone but themselves (2026-11-14).
pub async fn confirm_new_password(who: AdminSession, context: Context) -> Response {
    let Some(id) = context.query.get("id").and_then(account_id_from) else {
        return redirect("/admin/users?notice=gone");
    };
    if id == who.account_id() {
        return change_answer(AccountChange::IsYou, "");
    }
    let account = match context.state.auth.account(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect("/admin/users?notice=gone"),
        Ok(Some(account)) => account,
    };
    if account.owner {
        return redirect("/admin/users?notice=outranked");
    }
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::NewPasswordTitle)) }
        dl {
            dt { (ui.t(Text::ColumnUsername)) }
            dd { (account.username) }
        }
        p { (ui.t(Text::NewPasswordBody)) }
        (button_with_value(&ui, ADMIN_USER_PASSWORD, "id", &account.id.get().to_string(), Text::ConfirmNewPasswordButton, None))
        p { a href=(ADMIN_USERS) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::NewPasswordTitle, false, main)
}

/// `POST /admin/users/password`: makes the password and shows it on this
/// page, once. It is never put in an address (a redirect or link), where
/// browsers and proxies keep it.
pub async fn new_password(who: AdminSession, HighRisk(posted): HighRisk) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = account_id_from(answer(&answers, "id")) else {
        return redirect("/admin/users?notice=gone");
    };
    let auth = &context.state.auth;
    let temporary = match auth.reset_password(&who, id, context.from, now()).await {
        Err(error) => return server_error(error),
        Ok(PasswordResetOutcome::Gone) => return change_answer(AccountChange::Gone, ""),
        Ok(PasswordResetOutcome::IsYou) => return change_answer(AccountChange::IsYou, ""),
        Ok(PasswordResetOutcome::Outranked) => return redirect("/admin/users?notice=outranked"),
        Ok(PasswordResetOutcome::External(Service::Jellyfin)) => {
            return redirect("/admin/users?notice=from_jellyfin");
        }
        Ok(PasswordResetOutcome::External(Service::Plex)) => {
            return redirect("/admin/users?notice=from_plex");
        }
        Ok(PasswordResetOutcome::External(Service::Provider)) => {
            return redirect("/admin/users?notice=from_provider");
        }
        Ok(PasswordResetOutcome::Done { temporary }) => temporary,
    };
    let username = match auth.account(&who, id).await {
        Ok(Some(account)) => account.username,
        _ => String::new(),
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::NewPasswordShownTitle)) }
        dl {
            dt { (ui.t(Text::ColumnUsername)) }
            dd { (username) }
            dt { (ui.t(Text::NewPasswordLabel)) }
            dd { code id="temporary-password" { (temporary) } }
        }
        p { (ui.t(Text::NewPasswordShownBody)) }
        (notice(&ui, NoticeKind::Important, Text::NewPasswordShownWarning))
        p { a href=(ADMIN_USERS) { (ui.t(Text::BackToUsersLink)) } }
    };
    page(&ui, Text::NewPasswordShownTitle, false, main)
}

// ----- an email address -----------------------------------------------------

/// `GET /admin/users/email?id=7`: set or remove someone's address. Their
/// new address waits for its link like any other (E1).
pub async fn email_form(who: AdminSession, context: Context) -> Response {
    let Some(id) = context.query.get("id").and_then(account_id_from) else {
        return redirect("/admin/users?notice=gone");
    };
    let account = match context.state.auth.account(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect("/admin/users?notice=gone"),
        Ok(Some(account)) => account,
    };
    email_page(&Ui::current(), &account, None, None)
}

fn email_page(
    ui: &Ui,
    account: &AccountListing,
    typed: Option<&str>,
    problem: Option<Text>,
) -> Response {
    let problems: Vec<Problem> = problem
        .map(|text| Problem {
            field: "email",
            text,
        })
        .into_iter()
        .collect();
    let current = account
        .email
        .as_ref()
        .map_or("", |email| email.address.as_str());
    let main = html! {
        (problem_list(ui, &problems))
        h1 { (ui.t(Text::SetEmailTitle)) }
        dl {
            dt { (ui.t(Text::ColumnUsername)) }
            dd { (account.username) }
        }
        p { (ui.t(Text::SetEmailIntro)) }
        form method="post" action=(ADMIN_USER_EMAIL) novalidate {
            (crate::web::ui::hidden_field("id", &account.id.get().to_string()))
            (text_field(ui, &TextField {
                name: "email",
                label: Text::EmailLabel,
                hint: Some(Text::SetEmailHint),
                value: typed.unwrap_or(current),
                problem: problem_for(&problems, "email"),
                autocomplete: "off",
                input: InputKind::Username,
            }))
            (submit_button(ui, Text::EmailSaveButton))
        }
        p { a href=(ADMIN_USERS) { (ui.t(Text::CancelLink)) } }
    };
    page(ui, Text::SetEmailTitle, !problems.is_empty(), main)
}

/// `POST /admin/users/email`.
pub async fn save_email(who: AdminSession, HighRisk(posted): HighRisk) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = account_id_from(answer(&answers, "id")) else {
        return redirect("/admin/users?notice=gone");
    };
    let typed = answer(&answers, "email").trim();
    let auth = &context.state.auth;
    let outcome = auth
        .set_email_for(
            &who,
            id,
            (!typed.is_empty()).then_some(typed),
            context.from,
            now(),
        )
        .await;
    let refused = match outcome {
        Err(error) => return server_error(error),
        Ok(Ok(EmailChange::Saved {
            address,
            confirm_code,
        })) => {
            return match send_confirm(&context, &address, &confirm_code).await {
                LinkSent::Sent => redirect("/admin/users?notice=email_sent"),
                LinkSent::NoMail => redirect("/admin/users?notice=email_no_mail"),
                LinkSent::Failed => redirect("/admin/users?notice=email_failed"),
            };
        }
        Ok(Ok(EmailChange::Removed)) => return redirect("/admin/users?notice=email_removed"),
        Ok(Ok(EmailChange::Unchanged)) => return redirect("/admin/users?notice=email_unchanged"),
        Ok(Ok(EmailChange::Gone)) => return redirect("/admin/users?notice=gone"),
        Ok(Err(EmailForRefused::IsHigherRank)) => return redirect("/admin/users?notice=owner"),
        Ok(Err(EmailForRefused::IsYou)) => return redirect("/admin/users?notice=yourself"),
        Ok(Ok(EmailChange::NotAnAddress)) => Text::NotAnEmailAddress,
    };
    match auth.account(&who, id).await {
        Err(error) => server_error(error),
        Ok(None) => redirect("/admin/users?notice=gone"),
        Ok(Some(account)) => email_page(&Ui::current(), &account, Some(typed), Some(refused)),
    }
}

// ----- access that ends (#315) ----------------------------------------------

/// Members whose access ends within this many days are listed as "Ending soon".
const SOON_DAYS: i64 = 7;
const DAY_SECONDS: i64 = 24 * 60 * 60;

/// "Access ends 2026-12-25", "None" or "Locked" for a member's row; "Never
/// ends" for an admin.
fn access_row_words(ui: &Ui, account: &AccountListing) -> String {
    if account.role != Role::Member {
        return ui.t(Text::AccessNeverEndsRow).to_string();
    }
    if account.locked.is_some() {
        return ui.t(Text::AccessLockedRow).to_string();
    }
    match account.access_until {
        Some(until) => {
            let mut words = ui.t(Text::AccessEndsLabel).to_string();
            words.push(' ');
            words.push_str(&crate::web::clock::day(until, &ui.time_zone));
            words
        }
        None => ui.t(Text::NoneShort).to_string(),
    }
}

/// Above the table: who is about to run out, and who has (when and why).
fn access_lists(
    ui: &Ui,
    accounts: &[AccountListing],
    in_apps: &std::collections::HashMap<i64, Vec<String>>,
) -> maud::Markup {
    let now = now();
    let mut soon: Vec<(&AccountListing, i64)> = accounts
        .iter()
        .filter(|account| account.role == Role::Member && account.locked.is_none())
        .filter_map(|account| account.access_until.map(|until| (account, until)))
        .filter(|(_, until)| *until > now && *until - now <= SOON_DAYS * DAY_SECONDS)
        .collect();
    soon.sort_by_key(|(_, until)| *until);
    let mut ended: Vec<(&AccountListing, i64, LockReason)> = accounts
        .iter()
        .filter(|account| account.role == Role::Member)
        .filter_map(|account| account.locked.map(|(at, why)| (account, at, why)))
        .collect();
    ended.sort_by_key(|(_, at, _)| std::cmp::Reverse(*at));
    html! {
        @if !soon.is_empty() {
            (crate::web::ui::section(ui, "access-soon-heading", Text::AccessSoonHeading, Some(html! { (ui.t(Text::AccessSoonIntro)) }), html! {
                ul {
                    @for (account, until) in &soon {
                        li {
                            a href=(format!("{}?id={}", ADMIN_USER_ACCESS, account.id.get())) { (account.username) }
                            (' ')
                            (ui.t(Text::AccessEndsLabel)) (' ') (crate::web::clock::day(*until, &ui.time_zone))
                        }
                    }
                }
            }))
        }
        @if !ended.is_empty() {
            (crate::web::ui::section(ui, "access-ended-heading", Text::AccessEndedHeading, Some(html! { (ui.t(Text::AccessEndedIntro)) }), html! {
                ul {
                    @for (account, at, why) in &ended {
                        li {
                            a href=(format!("{}?id={}", ADMIN_USER_ACCESS, account.id.get())) { (account.username) }
                            (' ')
                            (ui.t(Text::AccessLockedOnLabel)) (' ') (crate::web::clock::day(*at, &ui.time_zone))
                            (':') (' ')
                            @match why {
                                LockReason::Ended => (ui.t(Text::AccessTimeRanOut)),
                                LockReason::ByAdmin => (ui.t(Text::AccessLockedByAdmin)),
                            }
                            @if let Some(names) = in_apps.get(&account.id.get()).filter(|names| !names.is_empty()) {
                                br;
                                small {
                                    (ui.t(Text::AccessStillInApps)) (' ')
                                    @for (index, name) in names.iter().enumerate() {
                                        @if index > 0 { (',') (' ') }
                                        (name)
                                    }
                                    ('.') (' ')
                                    (ui.t(Text::AccessStillInAppsHow))
                                }
                            }
                        }
                    }
                }
            }))
        }
    }
}

/// `GET /admin/users/time?id=7`: change when someone's access ends, or lock
/// or unlock them. A member only; each button is a form of its own.
pub async fn access_form(who: AdminSession, context: Context) -> Response {
    let Some(id) = context.query.get("id").and_then(account_id_from) else {
        return redirect("/admin/users?notice=gone");
    };
    let account = match context.state.auth.account(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect("/admin/users?notice=gone"),
        Ok(Some(account)) => account,
    };
    if account.id == who.account_id() {
        return change_answer(AccountChange::IsYou, "");
    }
    if account.role != Role::Member {
        return change_answer(AccountChange::IsAdmin, "");
    }
    let ui = Ui::current();
    let id_text = account.id.get().to_string();
    let can_unlock = matches!(account.locked, Some((_, LockReason::ByAdmin)))
        && account.access_until.is_none_or(|until| until > now());
    let main = html! {
        h1 { (ui.t(Text::AccessPageTitle)) }
        dl {
            dt { (ui.t(Text::ColumnUsername)) }
            dd { (account.username) }
            dt { (ui.t(Text::ColumnAccess)) }
            dd { (access_row_words(&ui, &account)) }
        }
        p { (ui.t(Text::AccessPageIntro)) }
        form method="post" action=(ADMIN_USER_ACCESS) novalidate {
            (crate::web::ui::hidden_field("id", &id_text))
            (crate::web::ui::hidden_field("action", "give"))
            div.field {
                label.label for="days" { (ui.t(Text::AccessGiveTimeLegend)) }
                select.text-input.short-input #days name="days" {
                    @for days in [7_i64, 30, 90] {
                        option value=(days) { (ui.t(Text::AccessGiveTimeChoice { days })) }
                    }
                    option value="365" { (ui.t(Text::AccessGiveTimeYear)) }
                    option value="custom" { (ui.t(Text::AccessGiveTimeCustom)) }
                }
            }
            (text_field(&ui, &TextField {
                name: "days_custom",
                label: Text::AccessGiveTimeCustomLabel { max: i64::from(ACCESS_DAYS_MAX) },
                hint: None,
                value: "",
                problem: None,
                autocomplete: "off",
                input: InputKind::Digits,
            }))
            (submit_button(&ui, Text::AccessGiveTimeButton))
        }
        (action_button(&ui, &id_text, "no_end", Text::AccessNoEndButton))
        @if can_unlock {
            p.hint { (ui.t(Text::AccessUnlockHint)) }
            (action_button(&ui, &id_text, "unlock", Text::AccessUnlockButton))
        }
        @if account.locked.is_none() {
            p.hint { (ui.t(Text::AccessLockNowHint)) }
            (action_button(&ui, &id_text, "lock", Text::AccessLockNowButton))
        }
        p { a href=(ADMIN_USERS) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::AccessPageTitle, false, main)
}

/// A button that posts one access action for one person.
fn action_button(ui: &Ui, id: &str, action: &'static str, text: Text) -> maud::Markup {
    html! {
        form method="post" action=(ADMIN_USER_ACCESS) {
            (crate::web::ui::hidden_field("id", id))
            (crate::web::ui::hidden_field("action", action))
            (crate::web::ui::secondary_button(ui, text, None))
        }
    }
}

/// `POST /admin/users/time`: one change to someone's access. Each is one
/// line in the activity log under the admin's name.
pub async fn save_access(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = account_id_from(answer(&answers, "id")) else {
        return redirect("/admin/users?notice=gone");
    };
    let (action, done) = match answer(&answers, "action") {
        "give" => {
            let days = match answer(&answers, "days") {
                "custom" => answer(&answers, "days_custom").trim().parse::<u16>().ok(),
                listed => listed.parse::<u16>().ok(),
            };
            let Some(days) = days else {
                return change_answer(AccountChange::BadDays, "");
            };
            (AccessAction::GiveTime(days), "access_saved")
        }
        "no_end" => (AccessAction::NoEnd, "access_saved"),
        "unlock" => (AccessAction::Unlock, "access_unlocked"),
        "lock" => (AccessAction::LockNow, "access_locked_now"),
        _ => return redirect("/admin/users?notice=gone"),
    };
    match context
        .state
        .auth
        .change_access(&who, id, action, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(change) => change_answer(change, done),
    }
}
