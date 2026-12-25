//! Publishing a site from Git (step 34, `f28`): the section on a site's
//! page, its forms, the webhook (`POST /hooks/git/{site}`), and the publish
//! job.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::gitpublish::{self, HookEvent, HostKind, Repository, Source};
use crate::sites::{SiteId, Upload, UploadOutcome, Uploader};
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_SITE_GIT, ADMIN_SITE_GIT_PUBLISH, ADMIN_SITE_GIT_REMOVE, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, hidden_field, notice, page, secondary_button,
    submit_button, text_field,
};
use crate::web::{AppState, Context, Posted, now};

/// Sites being published now, and whether another push came meanwhile.
static RUNNING: LazyLock<Mutex<HashMap<i64, bool>>> = LazyLock::new(Mutex::default);

const SECRET: &str = "hook";
const READ_TOKEN: &str = "read";

/// The webhook address for a site.
async fn hook_address(context: &Context, site: i64) -> String {
    let path = format!("/hooks/git/{site}");
    match super::email_links::full_link(&context.state, &path).await {
        Some(link) => link,
        None => {
            let host = context.host.clone().unwrap_or_default();
            ["http://", host.as_str(), path.as_str()].concat()
        }
    }
}

/// The section on a site's page.
pub async fn section(context: &Context, site: i64, problems: &[Problem]) -> Markup {
    let ui = Ui::current();
    // Left out while Git publishing is switched off (#301).
    if !matches!(
        crate::features::Features::load(&context.state.db).await,
        Ok(on) if on.git
    ) {
        return html! {};
    }
    let found = context
        .state
        .db
        .read(move |db| gitpublish::source(db, site))
        .await
        .ok()
        .flatten();
    html! {
        h2 #git { (ui.t(Text::GitHeading)) }
        p { (ui.t(Text::GitIntro)) }
        @if let Some(source) = &found {
            p {
                (ui.t(Text::GitFromWord)) (' ') code { (source.repository.shown()) }
                (' ') (ui.t(Text::GitBranchWord)) (' ') code { (source.branch) }
                @if !source.folder.is_empty() {
                    (' ') (ui.t(Text::GitFolderWord)) (' ') code { (source.folder) }
                }
            }
            p { (ui.t(Text::GitHookAddressWord)) (' ') code { (hook_address(context, site).await) } }
            @if let (Some(at), Some(result)) = (source.last_at, &source.last_result) {
                @let when = crate::web::clock::Moment::in_zone(at, &ui.time_zone);
                p { (ui.t(Text::GitLastWord)) (' ') time datetime=(when.machine) { (when.shown) } (' ') ("·") (' ') (result) }
            }
            div.message-actions {
                form method="post" action=(ADMIN_SITE_GIT_PUBLISH) {
                    (hidden_field("id", &site.to_string()))
                    (secondary_button(&ui, Text::GitPublishNowButton, None))
                }
                form method="post" action=(ADMIN_SITE_GIT_REMOVE) {
                    (hidden_field("id", &site.to_string()))
                    (secondary_button(&ui, Text::GitStopButton, None))
                }
            }
            h3 { (ui.t(Text::GitChangeHeading)) }
        }
        form method="post" action=(ADMIN_SITE_GIT) novalidate {
            (hidden_field("id", &site.to_string()))
            div.field {
                label.label for="git_kind" { (ui.t(Text::GitKindLabel)) }
                select.text-input #git_kind name="git_kind" {
                    @let kind = found.as_ref().map_or("forgejo", |source| source.repository.kind.key());
                    option value="forgejo" selected[kind == "forgejo"] { (ui.t(Text::GitKindForgejo)) }
                    option value="github" selected[kind == "github"] { (ui.t(Text::GitKindGitHub)) }
                }
            }
            (text_field(&ui, &TextField {
                name: "repository",
                label: Text::GitRepositoryLabel,
                hint: Some(Text::GitRepositoryHint),
                value: &found.as_ref().map(|s| s.repository.shown()).unwrap_or_default(),
                problem: crate::web::pages::common::problem_for(problems, "repository"),
                autocomplete: "off",
                input: InputKind::Code,
            }))
            (text_field(&ui, &TextField {
                name: "branch",
                label: Text::GitBranchLabel,
                hint: None,
                value: &found.as_ref().map_or_else(|| "main".to_string(), |s| s.branch.clone()),
                problem: crate::web::pages::common::problem_for(problems, "branch"),
                autocomplete: "off",
                input: InputKind::Code,
            }))
            (text_field(&ui, &TextField {
                name: "folder",
                label: Text::GitFolderLabel,
                hint: Some(Text::GitFolderHint),
                value: &found.as_ref().map(|s| s.folder.clone()).unwrap_or_default(),
                problem: crate::web::pages::common::problem_for(problems, "folder"),
                autocomplete: "off",
                input: InputKind::Code,
            }))
            (text_field(&ui, &TextField {
                name: "read_token",
                label: Text::GitReadTokenLabel,
                hint: Some(Text::GitReadTokenHint),
                value: "",
                problem: None,
                autocomplete: "off",
                input: InputKind::secret(found.as_ref().is_some_and(|s| s.read_token.is_some())),
            }))
            (submit_button(&ui, Text::GitSaveButton))
        }
    }
}

/// `POST /admin/sites/git`: sets up (or changes) a site's Git source, and
/// shows the webhook's secret once.
pub async fn save(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    if let Some(refused) = super::admin_features::off(&context, |on| on.git).await {
        return refused;
    }
    let Ok(site) = answer(&answers, "id").parse::<i64>() else {
        return redirect("/admin/pages/subdomains?notice=site_gone");
    };
    let kind = HostKind::from_key(answer(&answers, "git_kind")).unwrap_or(HostKind::Forgejo);
    let repository = Repository::parse(kind, answer(&answers, "repository"));
    let branch = answer(&answers, "branch").trim().to_string();
    let folder = answer(&answers, "folder")
        .trim()
        .trim_matches('/')
        .to_string();
    let read_token = answer(&answers, "read_token").trim().to_string();
    let mut problems = Vec::new();
    if repository.is_none() {
        problems.push(Problem {
            field: "repository",
            text: Text::GitRepositoryProblem,
        });
    }
    if !gitpublish::branch_ok(&branch) {
        problems.push(Problem {
            field: "branch",
            text: Text::GitBranchProblem,
        });
    }
    if !gitpublish::folder_ok(&folder) {
        problems.push(Problem {
            field: "folder",
            text: Text::GitFolderProblem,
        });
    }
    let token_ok = read_token.len() <= 200 && read_token.bytes().all(|b| b.is_ascii_graphic());
    if !token_ok {
        problems.push(Problem {
            field: "read_token",
            text: Text::GitReadTokenProblem,
        });
    }
    let (Some(repository), true) = (repository, problems.is_empty()) else {
        return super::admin_sites::show_with_problems(
            &who.as_admin(),
            &context,
            SiteId::new(site),
            &problems,
        )
        .await;
    };
    let Some(secret) = gitpublish::new_secret() else {
        return server_error(crate::auth::AuthError::Interrupted);
    };
    let sealer = context.state.auth.git_sealer();
    let (Ok(sealed_secret), sealed_token) = (
        sealer.seal(site, SECRET, &secret),
        (!read_token.is_empty()).then(|| sealer.seal(site, READ_TOKEN, &read_token)),
    ) else {
        return server_error(crate::auth::AuthError::Interrupted);
    };
    let sealed_token = match sealed_token {
        None => None,
        Some(Ok(sealed)) => Some(sealed),
        Some(Err(_)) => return server_error(crate::auth::AuthError::Interrupted),
    };
    let admin = who.as_admin();
    let (from, at, shown) = (context.from, now(), repository.shown());
    let saved = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let address = gitpublish::site_address(&transaction, site)?;
            let Some(address) = address else {
                return Ok(false);
            };
            // A changed repository without a new read token keeps none: a
            // token is only ever sent to the host it was typed for.
            let kept_token = match (&sealed_token, gitpublish::source(&transaction, site)?) {
                (Some(_), _) => sealed_token.clone(),
                (None, Some(old)) if old.repository == repository => old.read_token,
                (None, _) => None,
            };
            gitpublish::save(
                &transaction,
                site,
                &repository,
                &branch,
                &folder,
                &sealed_secret,
                kept_token.as_deref(),
                admin.account_id().get(),
            )?;
            record_admin_change(
                &transaction,
                at,
                &admin,
                Event::SettingChanged,
                gitpublish::LOG_SUBJECT,
                Some(("", &gitpublish::log_words(&address, &shown))),
                from,
            )?;
            // Git publishing can replace the site's files (#212).
            crate::auth::tell_admin(&transaction, admin.account_id(), at, |co_admin| {
                crate::auth::co_admin::said::git_publishing(
                    co_admin,
                    true,
                    &gitpublish::log_words(&address, &shown),
                )
            })?;
            transaction.commit()?;
            Ok(true)
        })
        .await;
    match saved {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(false) => redirect("/admin/pages/subdomains?notice=site_gone"),
        Ok(true) => {
            let ui = Ui::current();
            let hook = hook_address(&context, site).await;
            let main = html! {
                p { a href=(gitpublish::site_page(site)) { (ui.t(Text::GitBackLink)) } }
                h1 { (ui.t(Text::GitSavedTitle)) }
                (notice(&ui, NoticeKind::Important, Text::GitSecretOnce))
                dl {
                    dt { (ui.t(Text::GitHookAddressWord)) }
                    dd { code { (hook) } }
                    dt { (ui.t(Text::GitSecretWord)) }
                    dd { code.key { (secret) } }
                    dt { (ui.t(Text::GitContentTypeWord)) }
                    dd { code { "application/json" } }
                    dt { (ui.t(Text::GitEventsWord)) }
                    dd { (ui.t(Text::GitEventsPush)) }
                }
                p { (ui.t(Text::GitWhereToPaste)) }
            };
            page(&ui, Text::GitSavedTitle, false, main)
        }
    }
}

/// `POST /admin/sites/git/remove` (two-step, logged).
pub async fn remove(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    if let Some(refused) = super::admin_features::off(&context, |on| on.git).await {
        return refused;
    }
    let Ok(site) = answer(&answers, "id").parse::<i64>() else {
        return redirect("/admin/pages/subdomains?notice=site_gone");
    };
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            if let Some(source) = gitpublish::source(&transaction, site)? {
                gitpublish::remove(&transaction, site)?;
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    gitpublish::LOG_SUBJECT,
                    Some((source.repository.shown().as_str(), "")),
                    from,
                )?;
                crate::auth::tell_admin(&transaction, admin.account_id(), at, |co_admin| {
                    crate::auth::co_admin::said::git_publishing(
                        co_admin,
                        false,
                        &source.repository.shown(),
                    )
                })?;
            }
            transaction.commit()?;
            Ok(())
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&gitpublish::site_page(site)),
    }
}

/// `POST /admin/sites/git/publish`: starts publishing the branch now. It
/// runs on its own (a big repository can take longer than a page may), and
/// the site's page shows how it went.
pub async fn publish_now(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if let Some(refused) = super::admin_features::off(&context, |on| on.git).await {
        return refused;
    }
    let Ok(site) = answer(&answers, "id").parse::<i64>() else {
        return redirect("/admin/pages/subdomains?notice=site_gone");
    };
    let (state, from) = (context.state.clone(), context.from);
    tokio::spawn(async move { publish(state, site, from).await });
    redirect(&gitpublish::site_page(site))
}

/// `POST /hooks/git/{site}`: a Git host's webhook. Only its signature counts;
/// a site without Git publishing answers the same as a wrong signature.
pub async fn hook(
    Path(site): Path<i64>,
    context: Context,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    let refused = || (StatusCode::UNAUTHORIZED, gitpublish::HOOK_REFUSED).into_response();
    // Wrong signatures count against the address, like wrong tokens (#214).
    let (from, at) = (context.from, now());
    match context
        .state
        .db
        .read(move |db| crate::tokens::must_wait(db, from, at))
        .await
    {
        Ok(false) => {}
        Ok(true) => return StatusCode::TOO_MANY_REQUESTS.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    // Switched off in Optional features (#301): refused like a site with no
    // source, after the same wait as one, before the body is read.
    match crate::features::Features::load(&context.state.db).await {
        Ok(on) if on.git => {}
        Ok(_) => return refused(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    let found = context
        .state
        .db
        .read(move |db| gitpublish::source(db, site))
        .await;
    let Ok(Some(source)) = found else {
        return refused();
    };
    let sealer = context.state.auth.git_sealer();
    let Some(secret) = sealer.open(site, SECRET, &source.hook_secret) else {
        return refused();
    };
    // The body is read only for a site with Git publishing and a request that
    // carries a signature (#131); the signature needs all of it.
    if !gitpublish::has_signature(source.repository.kind, &headers) {
        return refused();
    }
    let Ok(body) = axum::body::to_bytes(body, gitpublish::MAX_HOOK_BYTES).await else {
        return (StatusCode::PAYLOAD_TOO_LARGE, gitpublish::HOOK_REFUSED).into_response();
    };
    if !gitpublish::signature_ok(source.repository.kind, &headers, &body, &secret) {
        let counted = context
            .state
            .db
            .call(move |db| crate::tokens::wrong_guess(db, from, at))
            .await;
        if let Err(error) = counted {
            crate::web::log_problem(&error);
        }
        return refused();
    }
    match gitpublish::hook_event(&headers) {
        HookEvent::Ping => (StatusCode::OK, "ok\n").into_response(),
        HookEvent::Other => (StatusCode::OK, gitpublish::HOOK_NOT_A_PUSH).into_response(),
        HookEvent::Push => {
            if gitpublish::pushed_branch(&body).as_deref() != Some(source.branch.as_str()) {
                return (StatusCode::OK, gitpublish::HOOK_OTHER_BRANCH).into_response();
            }
            let (state, from) = (context.state.clone(), context.from);
            tokio::spawn(async move { publish(state, site, from).await });
            (StatusCode::ACCEPTED, "publishing\n").into_response()
        }
    }
}

/// Removes a site from [`RUNNING`] however its publish ends: finished,
/// failed, cancelled or panicked (review, 2026-11-18: a lost entry stopped
/// the site publishing until Bottleship restarted).
struct Running(i64);

impl Drop for Running {
    fn drop(&mut self) {
        if let Ok(mut running) = RUNNING.lock() {
            running.remove(&self.0);
        }
    }
}

/// One Git publish at a time across all sites: each can hold a big archive
/// in memory.
static ONE_AT_A_TIME: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

/// Publishes a site's branch. One at a time per site: a push during a
/// publish runs one more publish afterwards. `from` is who asked (the Git
/// host's or the admin's address), for the activity log.
pub async fn publish(state: AppState, site: i64, from: std::net::IpAddr) {
    {
        let Ok(mut running) = RUNNING.lock() else {
            return;
        };
        if let Some(again) = running.get_mut(&site) {
            *again = true;
            return;
        }
        running.insert(site, false);
    }
    let _running = Running(site);
    let Ok(_turn) = ONE_AT_A_TIME.acquire().await else {
        return;
    };
    loop {
        let result = publish_once(&state, site, from).await;
        let at = now();
        let _ = state
            .db
            .call(move |db| gitpublish::note_result(db, site, &result, at))
            .await;
        let Ok(mut running) = RUNNING.lock() else {
            return;
        };
        match running.get_mut(&site) {
            Some(again) if *again => *again = false,
            _ => return,
        }
    }
}

/// One publish. Gives a short result for the site's page.
async fn publish_once(state: &AppState, site: i64, from: std::net::IpAddr) -> String {
    let ui = Ui::current();
    let found = state
        .db
        .read(move |db| {
            Ok((
                gitpublish::source(db, site)?,
                gitpublish::site_address(db, site)?,
                gitpublish::last_hash(db, site)?,
            ))
        })
        .await;
    let Ok((Some(source), Some(address), last_hash)) = found else {
        return ui.t(Text::GitResultGone).into_owned();
    };
    let Source {
        repository,
        branch,
        folder,
        read_token,
        set_by,
        ..
    } = source;
    let token =
        read_token.and_then(|sealed| state.auth.git_sealer().open(site, READ_TOKEN, &sealed));
    let bytes = match gitpublish::download(&repository, &branch, token.as_deref(), None).await {
        Ok(bytes) => bytes,
        Err(failed) => {
            return gitpublish::with_detail(&ui.t(Text::GitResultDownload), &failed.to_string());
        }
    };
    // The same archive as last time (a replayed webhook, a second press):
    // nothing to publish, so no rollback version is pushed out.
    let hash = <sha2::Sha256 as sha2::Digest>::digest(&bytes).to_vec();
    if last_hash.as_deref() == Some(hash.as_slice()) {
        return ui.t(Text::GitResultUnchanged).into_owned();
    }
    let store = crate::sites::store::FileStore::new(state.db.data_dir());
    let written =
        tokio::task::spawn_blocking(move || -> std::io::Result<crate::sites::store::Incoming> {
            let mut incoming = store.upload_file()?;
            std::io::Write::write_all(&mut incoming, &bytes)?;
            Ok(incoming)
        })
        .await;
    let Ok(Ok(incoming)) = written else {
        return ui.t(Text::GitResultDisk).into_owned();
    };
    let upload = Upload {
        file_name: [repository.name.as_str(), ".zip"].concat(),
        file: incoming,
        folder,
    };
    let by = Uploader::Script {
        made_by: set_by,
        label: gitpublish::uploader_label(&repository),
        recheck: crate::sites::Recheck::Git { address, set_by },
    };
    match state
        .sites()
        .upload_by(by, SiteId::new(site), upload, from, now())
        .await
    {
        Ok(UploadOutcome::Uploaded(number)) => {
            let _ = state
                .db
                .call(move |db| gitpublish::note_hash(db, site, &hash))
                .await;
            ui.t(Text::GitResultPublished { version: number })
                .into_owned()
        }
        Ok(UploadOutcome::Refused(refused)) => ui
            .t(super::admin_sites::upload_problem(&refused))
            .into_owned(),
        Ok(UploadOutcome::SiteGone) => ui.t(Text::GitResultGone).into_owned(),
        Err(_) => ui.t(Text::GitResultDisk).into_owned(),
    }
}
