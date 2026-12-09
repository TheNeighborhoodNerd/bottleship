//! Hosted websites in the admin backend (roadmap step 7: f24, f26, f27; and
//! step 8, f25): the list, adding a site, uploading a new version, going
//! back to an earlier one, who can open each site, its place in the menu,
//! and deleting a site after a confirmation page.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, Exposure, GroupId, Rank};
use crate::net::is_local_name;
use crate::sites::{
    AddressRefused, KEEP_VERSIONS, MAX_ADDRESS_CHARS, MAX_SITE_ENTRIES, NewSiteOutcome, SiteId,
    SiteInfo, UploadOutcome, UploadRefused, VersionId, VersionInfo, host_name,
    visitors::{Direction, SiteAccess},
    zip::ZipRefused,
};
use crate::web::clock::Moment;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_subdomains::{
    Kind, address_hint, cloudflare_box, cloudflare_on, full_address, new_heading, publish_if_asked,
    steps_left,
};
use crate::web::pages::admin_users::{group_boxes, ticked_groups};
use crate::web::pages::common::{
    ADMIN_SITE, ADMIN_SITE_ACCESS, ADMIN_SITE_ADD, ADMIN_SITE_DELETE, ADMIN_SITE_UPLOAD,
    ADMIN_SITE_USE_VERSION, ADMIN_SUBDOMAINS, answer, problem_for, redirect, server_error,
    site_url,
};
use crate::web::text::Text;
use crate::web::ui::{
    Choice, FileField, InputKind, NoticeKind, Problem, TextField, Ui, checkboxes, choices,
    file_field, hidden_field, notice, page, problem_list, secondary_button, submit_button,
    text_field_hinted,
};
use crate::web::{Context, Posted, UploadedSite, now};

const ACCEPTED_FILES: &str = ".zip,.html,.htm";

fn site_id_from(text: &str) -> Option<SiteId> {
    text.parse::<i64>().ok().map(SiteId::new)
}

/// The page for managing one site.
fn manage_page(id: SiteId) -> String {
    format!("{}?id={}", ADMIN_SITE, id.get())
}

fn site_page(id: SiteId, notice: &str) -> String {
    format!("{}&notice={notice}", manage_page(id))
}

/// The short words for who may open a site, for the list.
pub(crate) fn access_short(access: &SiteAccess) -> Text {
    match access {
        SiteAccess::Everyone => Text::AccessEveryoneShort,
        SiteAccess::SignedIn => Text::AccessSignedInShort,
        SiteAccess::RankAndAbove(Rank::SuperUser) => Text::AccessSuperUsersShort,
        SiteAccess::RankAndAbove(_) => Text::AccessPowerUsersShort,
        SiteAccess::Groups(_) => Text::AccessGroupsShort,
        SiteAccess::Admins => Text::AccessAdminsShort,
    }
}

const ACCESS_CHOICES: [Choice; 6] = [
    Choice {
        value: "admins",
        label: Text::AccessAdminsChoice,
    },
    Choice {
        value: "super_users",
        label: Text::AccessSuperUsersChoice,
    },
    Choice {
        value: "power_users",
        label: Text::AccessPowerUsersChoice,
    },
    Choice {
        value: "signed_in",
        label: Text::AccessSignedInChoice,
    },
    Choice {
        value: "groups",
        label: Text::AccessGroupsChoice,
    },
    Choice {
        value: "everyone",
        label: Text::AccessEveryoneChoice,
    },
];

pub(crate) fn upload_problem(refused: &UploadRefused) -> Text {
    match refused {
        UploadRefused::NoFile => Text::UploadMissing,
        UploadRefused::WrongKind => Text::UploadWrongKind,
        UploadRefused::NoFrontPage => Text::UploadNoFrontPage,
        UploadRefused::NoSpace { needed, free } => Text::UploadNoSpace {
            needed_mb: needed.div_ceil(1_000_000),
            free_mb: free / 1_000_000,
        },
        UploadRefused::Zip(refused) => match refused {
            ZipRefused::NotAZip => Text::ZipNotAZip,
            ZipRefused::Damaged => Text::ZipDamaged,
            ZipRefused::Locked => Text::ZipLocked,
            ZipRefused::UnusualPacking | ZipRefused::UnusualLayout => Text::ZipUnusual,
            ZipRefused::TooManyFiles => Text::ZipTooManyFiles {
                max: MAX_SITE_ENTRIES,
            },
            ZipRefused::BadName(_) => Text::ZipBadName,
            ZipRefused::SameNameTwice => Text::ZipSameNameTwice,
        },
    }
}

fn address_problem(refused: &AddressRefused) -> Text {
    match refused {
        AddressRefused::Empty => Text::AddressMissing,
        AddressRefused::TooLong => Text::AddressTooLong {
            max: MAX_ADDRESS_CHARS,
        },
        AddressRefused::BadCharacters => Text::AddressBadCharacters,
        AddressRefused::NeedsDot => Text::AddressNeedsDot,
        AddressRefused::OnlyNumbers => Text::AddressOnlyNumbers,
        AddressRefused::BottleshipOwnAddress => Text::AddressIsBottleshipOwn,
    }
}

// ----- adding ----------------------------------------------------------------

/// `GET /admin/pages/subdomains/new?kind=website`: the form to add a website
/// with its first upload.
pub async fn new_form(who: AdminSession, context: Context) -> Response {
    render_new(&who, &context, "", &[]).await
}

async fn render_new(
    _who: &AdminSession,
    context: &Context,
    typed_address: &str,
    problems: &[Problem],
) -> Response {
    let (domain, cloudflare) = match (
        super::admin_subdomains::domain(context).await,
        cloudflare_on(context).await,
    ) {
        (Ok(domain), Ok(on)) => (domain, on),
        (Err(error), _) | (_, Err(error)) => return server_error(error),
    };
    let owner = match &context.session {
        Some(session) => super::common::is_owner(context, session.account_id()).await,
        None => false,
    };
    let ui = Ui::current();
    let hint = address_hint(&ui, domain.as_deref());
    let main = html! {
        (problem_list(&ui, problems))
        (new_heading(&ui, Kind::Website))
        p { (ui.t(Text::SitesIntro)) }
        form method="post" action=(ADMIN_SITE_ADD) enctype="multipart/form-data" novalidate {
            (text_field_hinted(&ui, &TextField {
                name: "address",
                label: Text::SiteAddressLabel,
                hint: None,
                value: typed_address,
                problem: problem_for(problems, "address"),
                autocomplete: "off",
                input: InputKind::Username,
            }, Some(hint)))
            (file_field(&ui, &FileField {
                name: "site_file",
                label: Text::SiteFileLabel,
                hint: Some(Text::SiteFileHint),
                problem: problem_for(problems, "site_file"),
                accept: ACCEPTED_FILES,
            }))
            (cloudflare_box(&ui, context, cloudflare, owner))
            (submit_button(&ui, Text::AddSiteButton))
        }
    };
    page(&ui, Text::AddSiteHeading, !problems.is_empty(), main)
}

/// `POST /admin/pages/subdomains/website/add`: adds a site with its first
/// upload.
pub async fn add(who: AdminSession, uploaded: UploadedSite) -> Response {
    let UploadedSite {
        context,
        answers,
        file,
    } = uploaded;
    let domain = match super::admin_subdomains::domain(&context).await {
        Err(error) => return server_error(error),
        Ok(domain) => domain,
    };
    let full = full_address(answer(&answers, "address"), domain.as_deref());
    let address = full.as_str();
    let file_problem = |text| Problem {
        field: "site_file",
        text,
    };
    let Some(file) = file else {
        let problems = [file_problem(Text::UploadMissing)];
        return render_new(&who, &context, address, &problems).await;
    };
    let bottleship_host = context.host.as_deref().and_then(host_name);
    let outcome = context
        .sites()
        .add(
            &who,
            address,
            bottleship_host.as_deref(),
            file,
            context.from,
            now(),
        )
        .await;
    let problem = match outcome {
        Err(error) => return server_error(error),
        Ok(NewSiteOutcome::Added(id)) => {
            // Publishing at Cloudflare needs two-factor, as on its own page.
            if let Some(crate::auth::Session::TwoStepAdmin(two_step)) = &context.session {
                let ticked = answer(&answers, "cloudflare") == "1";
                if let Err(error) = publish_if_asked(&context, two_step, ticked, address).await {
                    return server_error(error);
                }
            }
            return redirect(&site_page(id, "added"));
        }
        Ok(NewSiteOutcome::AddressTaken) => Problem {
            field: "address",
            text: Text::AddressTaken,
        },
        Ok(NewSiteOutcome::AddressRefused(refused)) => Problem {
            field: "address",
            text: address_problem(&refused),
        },
        Ok(NewSiteOutcome::UploadRefused(refused)) => file_problem(upload_problem(&refused)),
    };
    render_new(&who, &context, address, &[problem]).await
}

// ----- one site -------------------------------------------------------------

/// `GET /admin/pages/subdomains/website?id=3`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let Some(id) = context.query.get("id").and_then(site_id_from) else {
        return redirect("/admin/pages/subdomains?notice=site_gone");
    };
    let number = |name: &str| {
        context
            .query
            .get(name)
            .and_then(|number| number.parse::<i64>().ok())
    };
    let message = match context.query.get("notice") {
        Some("added") => Some((NoticeKind::Done, Text::SiteAddedNotice)),
        Some("uploaded") => number("version")
            .map(|number| (NoticeKind::Done, Text::VersionUploadedNotice { number })),
        Some("access_saved") => Some((NoticeKind::Done, Text::AccessSavedNotice)),
        Some("switched") => number("version")
            .map(|number| (NoticeKind::Done, Text::VersionChangedNotice { number })),
        _ => None,
    };
    render_site(&who, &context, id, message, &[]).await
}

/// The site's page with problems from another form on it (Publish from
/// Git, step 34).
pub(crate) async fn show_with_problems(
    who: &AdminSession,
    context: &Context,
    id: SiteId,
    problems: &[Problem],
) -> Response {
    let mut response = render_site(who, context, id, None, problems).await;
    if response.status() == axum::http::StatusCode::OK {
        *response.status_mut() = axum::http::StatusCode::UNPROCESSABLE_ENTITY;
    }
    response
}

async fn render_site(
    who: &AdminSession,
    context: &Context,
    id: SiteId,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
) -> Response {
    let site = match context.sites().site(who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect("/admin/pages/subdomains?notice=site_gone"),
        Ok(Some(site)) => site,
    };
    let link = site_url(context, &site.address).await;
    let groups = match context.state.auth.groups(who).await {
        Err(error) => return server_error(error),
        Ok(groups) => groups,
    };
    let ticked: Vec<GroupId> = match &site.access {
        SiteAccess::Groups(groups) => groups.clone(),
        _ => Vec::new(),
    };
    // On the home network only local names get through (see `crate::net`).
    let home_only = matches!(
        context.state.auth.exposure().await,
        Ok(Exposure::HomeNetworkOnly)
    );
    let turned_away = home_only && !is_local_name(&site.address, &context.state.home_networks);
    let git = super::admin_site_git::section(context, site.id.get(), problems).await;
    // Files from other sites (#464), once something is uploaded.
    let outside = if site.live.is_some() {
        match super::outside_panel::for_place(context, crate::sites::allowed::Place::Site(site.id))
            .await
        {
            Err(error) => return server_error(error),
            Ok(panel) => Some(panel),
        }
    } else {
        None
    };
    let added = context.query.get("notice") == Some("added");
    let steps = if added {
        match steps_left(context, &site.address, Kind::Website).await {
            Err(error) => return server_error(error),
            Ok(steps) => Some(steps),
        }
    } else {
        None
    };
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        p { a href=(ADMIN_SUBDOMAINS) { (ui.t(Text::BackToSubdomains)) } }
        h1 #site-heading { (site.address) }
        (super::admin_subdomains::pages_tabs(&ui, ""))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if let Some(steps) = steps {
            (steps)
        }
        @if site.bottleships_own {
            (notice(&ui, NoticeKind::Important, Text::SiteAddressIsBottleshipsNotice))
        }
        @if turned_away {
            (notice(&ui, NoticeKind::Important, Text::SiteAddressNotLocalNotice))
        }
        p { a href=(link) { (ui.t(Text::OpenSiteLink)) } }
        p.note { (ui.t(Text::SiteAddressSetUpNote)) }

        h2 { (ui.t(Text::AccessHeading)) }
        form method="post" action=(ADMIN_SITE_ACCESS) {
            (hidden_field("id", &site.id.get().to_string()))
            (choices(&ui, "access", Text::AccessLegend, &ACCESS_CHOICES, access_word(&site.access)))
            (checkboxes(&ui, "group", Text::GroupsLegend, &group_boxes(&groups, &ticked), Text::NoGroupsToChoose))
            (submit_button(&ui, Text::SaveAccessButton))
        }

        h2 { (ui.t(Text::UploadVersionHeading)) }
        form method="post" action=(ADMIN_SITE_UPLOAD) enctype="multipart/form-data" novalidate {
            (hidden_field("id", &site.id.get().to_string()))
            (file_field(&ui, &FileField {
                name: "site_file",
                label: Text::SiteFileLabel,
                hint: Some(Text::NewVersionFileHint { keep: KEEP_VERSIONS }),
                problem: problem_for(problems, "site_file"),
                accept: ACCEPTED_FILES,
            }))
            (submit_button(&ui, Text::UploadButton))
        }

        (git)

        h2 #versions-heading { (ui.t(Text::VersionsHeading)) }
        (versions_table(&ui, &site))

        @if let Some(outside) = outside {
            (outside)
        }

        p { a href=(format!("{}?id={}", ADMIN_SITE_DELETE, site.id.get())) { (ui.t(Text::DeleteSiteLink)) } }
    };
    page(&ui, Text::SiteTitle, !problems.is_empty(), main)
}

fn versions_table(ui: &Ui, site: &SiteInfo) -> Markup {
    table_box(
        "versions-heading",
        html! {
            table {
                thead {
                    tr {
                        th scope="col" { (ui.t(Text::ColumnVersion)) }
                        th scope="col" { (ui.t(Text::ColumnStatus)) }
                        th scope="col" { (ui.t(Text::ColumnUploaded)) }
                        th scope="col" { (ui.t(Text::ColumnBy)) }
                        th scope="col" { (ui.t(Text::ColumnFile)) }
                        th scope="col" { (ui.t(Text::ColumnFiles)) }
                        th scope="col" { (ui.t(Text::ColumnSize)) }
                    }
                }
                tbody {
                    @for version in &site.versions {
                        (version_row(ui, site, version))
                    }
                }
            }
        },
    )
}

fn version_row(ui: &Ui, site: &SiteInfo, version: &VersionInfo) -> Markup {
    let when = Moment::in_zone(version.uploaded_at, &ui.time_zone);
    let is_live = site.live == Some(version.id);
    let number = version.number.to_string();
    html! {
        tr {
            th scope="row" { (ui.t(Text::VersionNumber { number: version.number })) }
            td {
                @if is_live {
                    strong { (ui.t(Text::VersionLive)) }
                } @else {
                    // One click puts this version back.
                    form method="post" action=(ADMIN_SITE_USE_VERSION) {
                        (hidden_field("id", &site.id.get().to_string()))
                        (hidden_field("version", &version.id.get().to_string()))
                        (secondary_button(ui, Text::UseVersionButton, Some((Text::UseVersionContext, &number))))
                    }
                }
            }
            td { time datetime=(when.machine) { (when.shown) } }
            td {
                @match &version.uploaded_by {
                    Some(name) => (name),
                    None => (ui.t(Text::NobodyNamed)),
                }
            }
            td { (version.file_name) }
            td { (version.file_count) }
            td { (ui.t(Text::FileSize { bytes: version.total_bytes })) }
        }
    }
}

/// `POST /admin/pages/subdomains/website/upload`: a new version of a site.
pub async fn upload(who: AdminSession, uploaded: UploadedSite) -> Response {
    let UploadedSite {
        context,
        answers,
        file,
    } = uploaded;
    let Some(id) = site_id_from(answer(&answers, "id")) else {
        return redirect("/admin/pages/subdomains?notice=site_gone");
    };
    let problem = |text| {
        [Problem {
            field: "site_file",
            text,
        }]
    };
    let Some(file) = file else {
        return render_site(&who, &context, id, None, &problem(Text::UploadMissing)).await;
    };
    let outcome = context
        .sites()
        .upload(&who, id, file, context.from, now())
        .await;
    match outcome {
        Err(error) => server_error(error),
        Ok(UploadOutcome::Uploaded(number)) => {
            redirect(&format!("{}&version={number}", site_page(id, "uploaded")))
        }
        Ok(UploadOutcome::SiteGone) => redirect("/admin/pages/subdomains?notice=site_gone"),
        Ok(UploadOutcome::Refused(refused)) => {
            let problems = problem(upload_problem(&refused));
            render_site(&who, &context, id, None, &problems).await
        }
    }
}

/// `POST /admin/pages/subdomains/website/use-version`: puts an earlier version back.
pub async fn use_version(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = site_id_from(answer(&answers, "id")) else {
        return redirect("/admin/pages/subdomains?notice=site_gone");
    };
    let Some(version) = answer(&answers, "version")
        .parse::<i64>()
        .ok()
        .map(VersionId::new)
    else {
        return redirect(&manage_page(id));
    };
    let sites = context.sites();
    match sites
        .use_version(&who, id, version, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(false) => redirect(&manage_page(id)),
        Ok(true) => {
            // The notice names the version by its number, as the page does.
            let number = match sites.site(&who, id).await {
                Ok(Some(site)) => site.live_version().map(|live| live.number),
                _ => None,
            };
            match number {
                Some(number) => {
                    redirect(&format!("{}&version={number}", site_page(id, "switched")))
                }
                None => redirect(&manage_page(id)),
            }
        }
    }
}

// ----- deleting -------------------------------------------------------------

/// `GET /admin/pages/subdomains/website/delete?id=3`: asks first. Deleting is a button on this
/// page, never a link, so nothing can delete a site just by being opened.
pub async fn confirm_delete(who: AdminSession, context: Context) -> Response {
    let Some(id) = context.query.get("id").and_then(site_id_from) else {
        return redirect("/admin/pages/subdomains?notice=site_gone");
    };
    let site = match context.sites().site(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect("/admin/pages/subdomains?notice=site_gone"),
        Ok(Some(site)) => site,
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::DeleteSiteTitle)) }
        dl {
            dt { (ui.t(Text::ColumnAddress)) }
            dd { (site.address) }
            dt { (ui.t(Text::VersionsHeading)) }
            dd { (site.versions.len()) }
        }
        p { (ui.t(Text::DeleteSiteBody)) }
        form method="post" action=(ADMIN_SITE_DELETE) {
            (hidden_field("id", &site.id.get().to_string()))
            (secondary_button(&ui, Text::ConfirmDeleteSiteButton, None))
        }
        p { a href=(format!("{}?id={}", ADMIN_SITE, site.id.get())) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::DeleteSiteTitle, false, main)
}

/// `POST /admin/pages/subdomains/website/delete`.
pub async fn delete(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = site_id_from(answer(&answers, "id")) else {
        return redirect("/admin/pages/subdomains?notice=site_gone");
    };
    match context.sites().delete(&who, id, context.from, now()).await {
        Err(error) => server_error(error),
        Ok(true) => redirect("/admin/pages/subdomains?notice=site_deleted"),
        Ok(false) => redirect("/admin/pages/subdomains?notice=site_gone"),
    }
}

// ----- who can open it, and the menu ----------------------------------------

fn access_word(access: &SiteAccess) -> &'static str {
    match access {
        SiteAccess::Everyone => "everyone",
        SiteAccess::SignedIn => "signed_in",
        SiteAccess::RankAndAbove(Rank::SuperUser) => "super_users",
        SiteAccess::RankAndAbove(_) => "power_users",
        SiteAccess::Groups(_) => "groups",
        SiteAccess::Admins => "admins",
    }
}

/// `POST /admin/pages/subdomains/website/access`. A choice the form didn't name properly
/// becomes "admins only": a tampered form can only make a site narrower.
pub async fn set_access(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = site_id_from(answer(&answers, "id")) else {
        return redirect("/admin/pages/subdomains?notice=site_gone");
    };
    let access = match answer(&answers, "access") {
        "everyone" => SiteAccess::Everyone,
        "signed_in" => SiteAccess::SignedIn,
        "power_users" => SiteAccess::RankAndAbove(Rank::PowerUser),
        "super_users" => SiteAccess::RankAndAbove(Rank::SuperUser),
        "groups" => SiteAccess::Groups(ticked_groups(&answers)),
        _ => SiteAccess::Admins,
    };
    match context
        .sites()
        .set_access(&who, id, access, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => redirect(&site_page(id, "access_saved")),
        Ok(false) => redirect("/admin/pages/subdomains?notice=site_gone"),
    }
}

/// `POST /admin/pages/subdomains/website/move`.
pub async fn move_site(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = site_id_from(answer(&answers, "id")) else {
        return redirect("/admin/pages/subdomains?notice=site_gone");
    };
    let direction = match answer(&answers, "direction") {
        "up" => Direction::Up,
        "down" => Direction::Down,
        _ => return redirect(ADMIN_SUBDOMAINS),
    };
    match context
        .sites()
        .move_in_menu(&who, id, direction, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => redirect(ADMIN_SUBDOMAINS),
        Ok(false) => redirect("/admin/pages/subdomains?notice=site_gone"),
    }
}

/// `POST /admin/pages/subdomains/website/hidden`. Only an explicit "1" or "0" counts.
pub async fn set_hidden(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = site_id_from(answer(&answers, "id")) else {
        return redirect("/admin/pages/subdomains?notice=site_gone");
    };
    let hidden = match answer(&answers, "hidden") {
        "1" => true,
        "0" => false,
        _ => return redirect(ADMIN_SUBDOMAINS),
    };
    match context
        .sites()
        .set_hidden(&who, id, hidden, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => redirect(ADMIN_SUBDOMAINS),
        Ok(false) => redirect("/admin/pages/subdomains?notice=site_gone"),
    }
}
